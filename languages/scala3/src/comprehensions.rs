//! `for` as the calls of `foreach`, `map`, `flatMap` and `withFilter` that the language
//! specification gives (ADR 0315, 1).
//!
//! The rewriting works on the syntax trees, so the inference and the lowering see the calls as if
//! they were written. An expression that no source text has gets offsets after the end of the text,
//! because the table of the types finds an expression by its offsets; its line and column are
//! those of the generator.

use mimoid_lang_common::peghs::{CstNode, Pos, Span};

enum Step {
    /// `p <- e`, and whether `case` comes before `p`.
    From(CstNode, CstNode, bool),
    /// `if g`
    If(CstNode),
    /// `p = e`
    Is(CstNode, CstNode),
}

struct Rewriter {
    /// The next offset without a node.
    offset: usize,
    /// The number of the names that were made.
    names: usize,
}

/// Replace each `for` of `root`.
pub(crate) fn rewrite(root: &mut CstNode) {
    let mut rewriter = Rewriter {
        offset: root.span.end.offset + 1,
        names: 0,
    };
    let mut open = vec![root];
    while let Some(node) = open.pop() {
        for child in &mut node.children {
            if child.kind == "ForExpr"
                && let Some(calls) = rewriter.comprehension(child)
            {
                *child = calls;
            }
        }
        open.extend(node.children.iter_mut().filter(|c| !c.is_token));
    }
}

fn node(kind: &str, span: &Span, children: Vec<CstNode>) -> CstNode {
    CstNode {
        is_token: false,
        kind: kind.to_owned(),
        label: None,
        text: String::new(),
        span: *span,
        children,
    }
}

fn token(kind: &str, span: &Span, text: &str) -> CstNode {
    let mut token = node(kind, span, Vec::new());
    token.is_token = true;
    text.clone_into(&mut token.text);
    token
}

/// `inner` in one node of each of `kinds`, from the outermost.
fn nested(kinds: &[&str], span: &Span, inner: CstNode) -> CstNode {
    kinds
        .iter()
        .rev()
        .fold(inner, |inner, kind| node(kind, span, vec![inner]))
}

fn text(span: &Span, text: &str) -> CstNode {
    token("TEXT", span, text)
}

fn id(span: &Span, name: &str) -> CstNode {
    node("Id", span, vec![token("PlainId", span, name)])
}

/// The one child of `pattern` that has no other form around it.
fn simple_pattern(pattern: &CstNode) -> Option<&CstNode> {
    let mut at = pattern;
    let kinds = ["Pattern1", "Pattern2", "InfixPattern", "SimplePattern"];
    let below = kinds.iter().position(|k| *k == at.kind)? + 1;
    for kind in &kinds[below..] {
        let mut rules = at.children.iter().filter(|c| !is_space(c));
        at = rules.next().filter(|c| c.kind == *kind)?;
        if rules.next().is_some() {
            return None;
        }
    }
    Some(at)
}

fn is_space(node: &CstNode) -> bool {
    node.collect_text().trim().is_empty() && !node.children.iter().any(|c| !is_space(c))
}

/// The variable that is all of `pattern`, with or without a type.
fn variable(pattern: &CstNode) -> Option<String> {
    let name = if let Some(var) = pattern.child_rule("PatVar") {
        var.collect_text()
    } else {
        let simple = simple_pattern(pattern)?;
        let mut parts = simple.children.iter().filter(|c| !is_space(c));
        let first = parts.next().filter(|c| c.kind == "SimplePattern1")?;
        if parts.next().is_some() {
            return None;
        }
        let name = first.child_rule("SimpleRef")?.child_rule("Id")?;
        if first.collect_text().trim() != name.collect_text().trim() {
            return None;
        }
        name.collect_text()
    };
    let name = name.trim();
    let is_variable = name.starts_with(|c: char| c == '_' || c.is_lowercase());
    (is_variable && name != "_").then(|| name.to_owned())
}

/// Whether every value of the type of `pattern` fits it, as far as the form tells.
fn fits_all(pattern: &CstNode) -> bool {
    if pattern.child_rule("PatVar").is_some() || variable(pattern).is_some() {
        return true;
    }
    let mut at = pattern;
    if let Some(inner) = at.child_rule("Pattern1") {
        at = inner;
    }
    if let Some(inner) = at.child_rule("Pattern2") {
        at = inner;
    }
    // `x @ p`
    let Some(infix) = at.child_rule("InfixPattern") else {
        return false;
    };
    let Some(simple) = simple_pattern(infix) else {
        return false;
    };
    match simple.child_rule("TuplePatterns") {
        Some(items) => items.child_rules("TuplePattern").iter().all(|item| {
            item.child_rule("Pattern")
                .and_then(|p| p.child_rule("Pattern1"))
                .is_some_and(fits_all)
        }),
        None => simple.collect_text().trim() == "_",
    }
}

fn steps(node: &CstNode, out: &mut Vec<Step>) {
    match node.kind.as_str() {
        "Generator" => {
            if let (Some(p), Some(e)) = (node.child_rule("Pattern1"), node.child_rule("Body")) {
                let is_case = node.children.iter().any(|c| c.text.trim() == "case");
                out.push(Step::From(p.clone(), e.clone(), is_case));
            }
        }
        "Guard" => out.extend(node.child_rule("PostfixExpr").cloned().map(Step::If)),
        "Enumerators" | "Enumerator" | "EnumeratorMore" | "ForEnums" => {
            for child in &node.children {
                if child.kind == "Pattern1" {
                    if let Some(e) = node.child_rule("Body") {
                        out.push(Step::Is(child.clone(), e.clone()));
                    }
                } else {
                    steps(child, out);
                }
            }
        }
        _ => {}
    }
}

impl Rewriter {
    /// A span without a node, at the line of `at`.
    fn span(&mut self, at: &Span) -> Span {
        let pos = |offset| Pos { offset, ..at.start };
        self.offset += 2;
        Span {
            start: pos(self.offset - 2),
            end: pos(self.offset - 1),
        }
    }

    fn name(&mut self) -> String {
        self.names += 1;
        format!("for_{}_", self.names)
    }

    fn comprehension(&mut self, node: &CstNode) -> Option<CstNode> {
        let mut all = Vec::new();
        for child in &node.children {
            steps(child, &mut all);
        }
        let tail = node.child_rule("ForTail").unwrap_or(node);
        let body = tail.child_rule("Body")?;
        let yields = tail.children.iter().any(|c| c.text.trim() == "yield");
        let names = if yields {
            ["map", "flatMap"]
        } else {
            ["foreach", "foreach"]
        };
        let block = self.block(body);
        self.calls(names, all.into(), block)
    }

    /// The calls for the steps of a `for` with the body `body`.
    fn calls(
        &mut self,
        names: [&str; 2],
        mut steps: std::collections::VecDeque<Step>,
        body: CstNode,
    ) -> Option<CstNode> {
        let Some(Step::From(mut pattern, from, is_case)) = steps.pop_front() else {
            return None;
        };
        let at = from.span;
        let mut value = self.parens(&from);
        if is_case || !fits_all(&pattern) {
            let yes = self.boolean(true, &at);
            let no = self.boolean(false, &at);
            let any = self.any(&at);
            let test = self.function(vec![(pattern.clone(), yes), (any, no)], &at);
            value = self.call(value, "withFilter", test, &at);
        }
        loop {
            match steps.pop_front() {
                None => {
                    let function = self.function(vec![(pattern, body)], &at);
                    let call = self.call(value, names[0], function, &at);
                    return Some(Self::postfix(call));
                }
                Some(Step::If(guard)) => {
                    let span = guard.span;
                    let guard = nested(&["Block", "BlockStat", "Expr", "Expr1"], &span, guard);
                    let test = self.function(vec![(pattern.clone(), guard)], &at);
                    value = self.call(value, "withFilter", test, &at);
                }
                Some(Step::Is(first, first_value)) => {
                    let mut aliases = vec![(first, first_value)];
                    while let Some(Step::Is(..)) = steps.front() {
                        if let Some(Step::Is(p, e)) = steps.pop_front() {
                            aliases.push((p, e));
                        }
                    }
                    // `e.map { case x @ p => d match { case y @ q => (x, y) } }`
                    let (bound, name) = self.bound(&pattern, &at);
                    let mut result = self.reference(&name, &at);
                    let mut cases = Vec::new();
                    for (p, e) in aliases {
                        let (bound, name) = self.bound(&p, &at);
                        let second = self.reference(&name, &at);
                        result = self.pair(result, second, &at);
                        pattern = self.pair_pattern(pattern, p, &at);
                        cases.push((bound, e));
                    }
                    let result = Self::postfix(result);
                    let mut inner = Self::statement(result);
                    for (p, e) in cases.into_iter().rev() {
                        let subject = self.parens(&e);
                        inner = self.matched(subject, p, inner, &at);
                    }
                    let function = self.function(vec![(bound, inner)], &at);
                    value = self.call(value, "map", function, &at);
                }
                Some(next @ Step::From(..)) => {
                    steps.push_front(next);
                    let rest = self.calls(names, steps, body)?;
                    let rest = Self::statement(rest);
                    let function = self.function(vec![(pattern, rest)], &at);
                    let call = self.call(value, names[1], function, &at);
                    return Some(Self::postfix(call));
                }
            }
        }
    }

    /// The `Block` of a `Body`.
    fn block(&mut self, body: &CstNode) -> CstNode {
        if let Some(block) = (body.child_rule("IndentBlock")).and_then(|b| b.child_rule("Block")) {
            return block.clone();
        }
        if let Some(expr) = body.child_rule("Expr") {
            return nested(&["Block", "BlockStat"], &expr.span, expr.clone());
        }
        // `=> case p => …`
        let span = self.span(&body.span);
        let mut parts = vec![text(&span, "{")];
        parts.extend(body.children.iter().cloned());
        parts.push(text(&span, "}"));
        let function = node("BlockExpr", &span, parts);
        let value = nested(&["SimpleExpr", "SimpleExpr0"], &span, function);
        let value = Self::postfix(value);
        Self::statement(value)
    }

    /// `(e)` as a `SimpleExpr`.
    fn parens(&mut self, body: &CstNode) -> CstNode {
        let span = self.span(&body.span);
        let inner = if let Some(expr) = body.child_rule("Expr") {
            vec![
                text(&span, "("),
                nested(&["ExprsInParens", "ExprInParens"], &expr.span, expr.clone()),
                text(&span, ")"),
            ]
        } else {
            let block = self.block(body);
            let block = nested(&["BraceBlock", "BraceStats"], &span, block);
            let parts = vec![text(&span, "{"), block, text(&span, "}")];
            vec![node("BlockExpr", &span, parts)]
        };
        let start = node("SimpleExpr0", &span, inner);
        node("SimpleExpr", &span, vec![start])
    }

    fn postfix(simple: CstNode) -> CstNode {
        let span = simple.span;
        nested(&["PostfixExpr", "InfixExpr", "PrefixExpr"], &span, simple)
    }

    /// The `Block` of the `PostfixExpr` `value`.
    fn statement(value: CstNode) -> CstNode {
        let span = value.span;
        nested(&["Block", "BlockStat", "Expr", "Expr1"], &span, value)
    }

    fn boolean(&mut self, value: bool, at: &Span) -> CstNode {
        let span = self.span(at);
        let literal = text(&span, if value { "true" } else { "false" });
        let kinds = [
            "SimpleExpr",
            "SimpleExpr0",
            "Literal",
            "SimpleLiteral",
            "BooleanLiteral",
        ];
        let value = nested(&kinds, &span, literal);
        let value = Self::postfix(value);
        Self::statement(value)
    }

    fn reference(&mut self, name: &str, at: &Span) -> CstNode {
        let span = self.span(at);
        let kinds = ["SimpleExpr", "SimpleExpr0", "SimpleRef"];
        nested(&kinds, &span, id(&span, name))
    }

    /// `(a, b)`
    fn pair(&mut self, a: CstNode, b: CstNode, at: &Span) -> CstNode {
        let span = self.span(at);
        let item = |e: CstNode| {
            let span = e.span;
            nested(&["ExprInParens", "Expr", "Expr1"], &span, Self::postfix(e))
        };
        let items = vec![item(a), text(&span, ","), item(b)];
        let parts = vec![
            text(&span, "("),
            node("ExprsInParens", &span, items),
            text(&span, ")"),
        ];
        nested(&["SimpleExpr"], &span, node("SimpleExpr0", &span, parts))
    }

    /// `e.name { … }`, where `value` is a `SimpleExpr`.
    fn call(&mut self, value: CstNode, name: &str, function: CstNode, at: &Span) -> CstNode {
        let start = self.wrapped(value);
        let member_span = self.span(at);
        let member = vec![text(&member_span, "."), id(&member_span, name)];
        let list_span = self.span(at);
        let list = nested(&["SimpleExprTail", "ArgumentExprs"], &list_span, function);
        let span = Span {
            start: start.span.start,
            end: list_span.end,
        };
        let member = node("SimpleExprTail", &member_span, member);
        node("SimpleExpr", &span, vec![start, member, list])
    }

    /// The `SimpleExpr0` of a `SimpleExpr`, in parentheses if something follows it.
    fn wrapped(&mut self, value: CstNode) -> CstNode {
        if let [start] = &value.children[..] {
            return start.clone();
        }
        let span = self.span(&value.span);
        let inner_span = value.span;
        let inner = Self::postfix(value);
        let kinds = ["ExprsInParens", "ExprInParens", "Expr", "Expr1"];
        let parts = vec![
            text(&span, "("),
            nested(&kinds, &inner_span, inner),
            text(&span, ")"),
        ];
        node("SimpleExpr0", &span, parts)
    }

    fn clauses(&mut self, cases: Vec<(CstNode, CstNode)>, at: &Span) -> CstNode {
        let span = self.span(at);
        let mut parts = Vec::new();
        for (pattern, body) in cases {
            let pattern_span = pattern.span;
            let clause_span = self.span(at);
            let body_span = body.span;
            let clause = vec![
                text(&clause_span, "case"),
                node("Pattern", &pattern_span, vec![pattern]),
                text(&clause_span, "=>"),
                node("CaseBody", &body_span, vec![body]),
            ];
            let clause = node("CaseClause", &clause_span, clause);
            parts.push(if parts.is_empty() {
                clause
            } else {
                node("CaseMore", &clause_span, vec![clause])
            });
        }
        node("CaseClauses", &span, parts)
    }

    /// `{ case p => b; … }`
    fn function(&mut self, cases: Vec<(CstNode, CstNode)>, at: &Span) -> CstNode {
        let clauses = self.clauses(cases, at);
        let span = self.span(at);
        let parts = vec![text(&span, "{"), clauses, text(&span, "}")];
        node("BlockExpr", &span, parts)
    }

    /// The block of `subject match { case p => body }`.
    fn matched(&mut self, subject: CstNode, p: CstNode, body: CstNode, at: &Span) -> CstNode {
        let clauses = self.clauses(vec![(p, body)], at);
        let span = self.span(at);
        let cases = vec![text(&span, "{"), clauses, text(&span, "}")];
        let clause = vec![text(&span, "match"), node("MatchCases", &span, cases)];
        let subject_span = subject.span;
        let subject = node("PrefixExpr", &subject_span, vec![subject]);
        let clause = node("MatchClause", &span, clause);
        let infix = node("InfixExpr", &span, vec![subject, clause]);
        Self::statement(node("PostfixExpr", &span, vec![infix]))
    }

    /// The pattern `_`.
    fn any(&mut self, at: &Span) -> CstNode {
        let span = self.span(at);
        let kinds = ["Pattern1", "Pattern2", "InfixPattern", "SimplePattern"];
        nested(&kinds, &span, text(&span, "_"))
    }

    /// `pattern` with a name for its value.
    fn bound(&mut self, pattern: &CstNode, at: &Span) -> (CstNode, String) {
        if let Some(name) = variable(pattern) {
            return (pattern.clone(), name);
        }
        let name = self.name();
        let span = self.span(at);
        let inner = nested(
            &["TuplePatterns", "TuplePattern", "Pattern"],
            &pattern.span,
            pattern.clone(),
        );
        let parts = vec![text(&span, "("), inner, text(&span, ")")];
        let inner = nested(
            &["InfixPattern"],
            &span,
            node("SimplePattern", &span, parts),
        );
        let parts = vec![id(&span, &name), text(&span, "@"), inner];
        let pattern = nested(&["Pattern1"], &span, node("Pattern2", &span, parts));
        (pattern, name)
    }

    /// The pattern `(a, b)`.
    fn pair_pattern(&mut self, a: CstNode, b: CstNode, at: &Span) -> CstNode {
        let span = self.span(at);
        let item = |p: CstNode| {
            let span = p.span;
            nested(&["TuplePattern", "Pattern"], &span, p)
        };
        let items = vec![item(a), text(&span, ","), item(b)];
        let parts = vec![
            text(&span, "("),
            node("TuplePatterns", &span, items),
            text(&span, ")"),
        ];
        let kinds = ["Pattern1", "Pattern2", "InfixPattern"];
        nested(&kinds, &span, node("SimplePattern", &span, parts))
    }
}
