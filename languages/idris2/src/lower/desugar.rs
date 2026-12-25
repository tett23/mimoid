//! Rewrites the forms that Idris 2 defines by other forms, before the types are checked
//! (ADR 0323, section 1). The rules are those of `Idris.Desugar` of the compiler.

use super::{OpTree, parse, quote, split_op_expr_base, split_prefix, tables};
use mimoid_lang_common::peghs::{CstNode, Span};

/// The source of the module `module` with the rewritten forms. `end` is an offset after the source.
pub(super) fn desugar(
    root: CstNode,
    module: &str,
    end: usize,
    fixities: &tables::FixityMap,
) -> CstNode {
    let mut rewriter = Rewriter {
        module,
        fixities,
        next: end,
        names: 0,
        at: Span::default(),
        bangs: Vec::new(),
        ns: None,
    };
    rewriter.node(root)
}

/// The name and the value of a `!e`.
type Bang = (String, CstNode);

struct Rewriter<'a> {
    module: &'a str,
    fixities: &'a tables::FixityMap,
    /// The offset of the next node. The checker tells nodes apart by their offsets.
    next: usize,
    names: usize,
    /// The place in the source that the new nodes stand for.
    at: Span,
    /// The names and values of the `!e` of the current scope, from the first.
    bangs: Vec<Bang>,
    /// The namespace of the `do` whose scope this is.
    ns: Option<String>,
}

fn operator(iop: &CstNode) -> String {
    let op = iop.collect_text();
    op.trim().trim_matches('`').trim().to_owned()
}

fn only_child<'n>(n: &'n CstNode, kind: &str) -> Option<&'n CstNode> {
    match &n.children[..] {
        [c] if !c.is_token && c.kind == kind => Some(c),
        _ => None,
    }
}

/// `e` of `(e)`.
fn bracketed(se: &CstNode) -> Option<&CstNode> {
    let be = only_child(se, "SimplerExpr")?.child_rule("BracketedExpr")?;
    let plain = be.child_rules("TypeExpr").len() == 1
        && !be.has_token("**")
        && ["IOperator", "NonEmptyTuple", "NestedDPair", "Expr"]
            .iter()
            .all(|k| be.child_rule(k).is_none())
        && be
            .child_rule("Tuple")
            .is_none_or(|t| t.child_rule("NonEmptyTuple").is_none());
    plain.then(|| only_child(be.child_rule("TypeExpr")?, "Expr"))?
}

impl Rewriter<'_> {
    fn rule(&mut self, kind: &str, children: Vec<CstNode>) -> CstNode {
        let mut span = self.at;
        span.start.offset = self.next;
        span.end.offset = self.next;
        self.next += 1;
        CstNode {
            is_token: false,
            kind: kind.to_owned(),
            label: None,
            text: String::new(),
            span,
            children,
        }
    }

    fn token(&mut self, kind: &str, text: &str) -> CstNode {
        let mut n = self.rule(kind, Vec::new());
        n.is_token = true;
        text.clone_into(&mut n.text);
        n
    }

    /// `kinds` around `inner`, the first outermost.
    fn wrap(&mut self, kinds: &[&str], inner: CstNode) -> CstNode {
        kinds
            .iter()
            .rev()
            .fold(inner, |n, kind| self.rule(kind, vec![n]))
    }

    fn fresh_name(&mut self, what: &str) -> String {
        self.names += 1;
        format!("_{what}{}", self.names)
    }

    /// The name `name`, in the namespace `ns`.
    fn name(&mut self, name: &str, ns: Option<&str>) -> CstNode {
        let is_word = name
            .chars()
            .next()
            .is_some_and(|c| c.is_alphabetic() || c == '_');
        let text = match (ns, is_word) {
            (None, true) => name.to_owned(),
            (None, false) => format!("({name})"),
            (Some(ns), true) => format!("{ns}.{name}"),
            (Some(ns), false) => format!("{ns}.({name})"),
        };
        let token = self.token("QIdentTok", &text);
        self.wrap(
            &["SimpleExpr", "SimplerExpr", "Atom", "Name", "QIdent"],
            token,
        )
    }

    fn paren(&mut self, te: CstNode) -> CstNode {
        self.wrap(&["SimpleExpr", "SimplerExpr", "BracketedExpr"], te)
    }

    fn app_expr(&mut self, ae: CstNode) -> CstNode {
        self.wrap(&["Expr", "OpExpr", "OpExprBase"], ae)
    }

    /// `n`, an `Expr`, a `TypeExpr` or an `AppExpr`, as a `SimpleExpr`.
    fn simple(&mut self, n: CstNode) -> CstNode {
        match n.kind.as_str() {
            "SimpleExpr" => n,
            "AppExpr" => match only_child(&n, "SimpleExpr") {
                Some(se) => se.clone(),
                None => {
                    let e = self.app_expr(n);
                    self.simple(e)
                }
            },
            "TypeExpr" => self.paren(n),
            _ => {
                let te = self.rule("TypeExpr", vec![n]);
                self.paren(te)
            }
        }
    }

    /// `n`, a `TypeExpr` or an `Expr`, as an `Expr`.
    fn expr(&mut self, n: CstNode) -> CstNode {
        if n.kind == "Expr" {
            return n;
        }
        if let Some(e) = only_child(&n, "Expr") {
            return e.clone();
        }
        let se = self.simple(n);
        let ae = self.rule("AppExpr", vec![se]);
        self.app_expr(ae)
    }

    /// The call of `f` with `args`, as an `AppExpr`.
    fn call(&mut self, f: CstNode, args: Vec<CstNode>) -> CstNode {
        let mut children = vec![f];
        for a in args {
            let a = self.simple(a);
            children.push(self.rule("ArgExpr", vec![a]));
        }
        self.rule("AppExpr", children)
    }

    fn lambda(&mut self, params: Vec<CstNode>, body: CstNode) -> CstNode {
        let mut items = Vec::new();
        for p in params {
            items.push(self.rule("BindItem", vec![p]));
        }
        let binds = self.rule("BindList", items);
        let te = match body.kind.as_str() {
            "TypeExpr" => body,
            _ => self.rule("TypeExpr", vec![body]),
        };
        let (slash, arrow) = (self.token("TEXT", "\\"), self.token("TEXT", "=>"));
        let lam = self.rule("Lam", vec![slash, binds, arrow, te]);
        let ae = self.rule("AppExpr", vec![lam]);
        self.app_expr(ae)
    }

    fn children(&mut self, mut n: CstNode) -> CstNode {
        n.children = std::mem::take(&mut n.children)
            .into_iter()
            .map(|c| self.node(c))
            .collect();
        n
    }

    /// `body`, a `TypeExpr` or an `Expr`, as a scope of `!e`.
    fn scope(&mut self, ns: Option<String>, body: CstNode) -> CstNode {
        let outer = (
            std::mem::take(&mut self.bangs),
            std::mem::replace(&mut self.ns, ns),
        );
        let body = self.node(body);
        let bangs = std::mem::take(&mut self.bangs);
        let body = self.bind(bangs, body);
        (self.bangs, self.ns) = outer;
        body
    }

    /// `body` after the values of `bangs`.
    fn bind(&mut self, bangs: Vec<Bang>, body: CstNode) -> CstNode {
        if bangs.is_empty() {
            return body;
        }
        let kind = body.kind.clone();
        let mut acts: Vec<CstNode> = bangs.into_iter().map(|b| self.bind_act(b)).collect();
        let e = self.expr(body);
        acts.push(self.rule("DoAct", vec![e]));
        let e = self.do_block(acts);
        match kind.as_str() {
            "TypeExpr" => self.rule("TypeExpr", vec![e]),
            _ => e,
        }
    }

    fn bind_act(&mut self, (name, e): Bang) -> CstNode {
        let name = self.token("TEXT", &name);
        let name = self.rule("DoBindName", vec![name]);
        let arrow = self.token("TEXT", "<-");
        let e = self.expr(e);
        self.rule("DoAct", vec![name, arrow, e])
    }

    /// A `do` of rewritten actions, in the namespace of the current scope.
    fn do_block(&mut self, acts: Vec<CstNode>) -> CstNode {
        if let Some(ns) = self.ns.clone() {
            return self.qualified_do(&ns, acts);
        }
        let block = self.rule("Block", acts);
        let word = self.token("TEXT", "do");
        let db = self.rule("DoBlock", vec![word, block]);
        let ae = self.rule("AppExpr", vec![db]);
        self.app_expr(ae)
    }

    /// The calls of `ns.(>>=)` and `ns.(>>)` that `acts` stand for.
    fn qualified_do(&mut self, ns: &str, mut acts: Vec<CstNode>) -> CstNode {
        let mut last = acts.pop().expect("a `do` has an action");
        let ends_with_value =
            matches!(&last.children[..], [e] if e.kind == "Expr") && !last.has_token("<-");
        if !ends_with_value {
            // The lowering reports it.
            acts.push(last);
            let block = self.rule("Block", acts);
            let db = self.rule("DoBlock", vec![block]);
            let ae = self.rule("AppExpr", vec![db]);
            return self.app_expr(ae);
        }
        let mut rest = last.children.pop().expect("one child");
        while let Some(mut act) = acts.pop() {
            if let Some(i) = act.children.iter().position(|c| c.kind == "NonEmptyBlock") {
                let block = act.children.swap_remove(i);
                rest = self.let_in(block, rest);
                continue;
            }
            if !act.has_token("<-") {
                let Some(e) = act.children.pop().filter(|e| e.kind == "Expr") else {
                    continue;
                };
                let seq = self.name(">>", Some(ns));
                let ae = self.call(seq, vec![e, rest]);
                rest = self.app_expr(ae);
                continue;
            }
            let e = act
                .child_rules("Expr")
                .last()
                .copied()
                .expect("`<-` has a value")
                .clone();
            let param = match act.child_rule("DoBindName") {
                Some(n) => {
                    let name = n.collect_text();
                    match name.trim() {
                        "_" => {
                            let hole = self.token("TEXT", "_");
                            self.wrap(&["SimpleExpr", "SimplerExpr", "Atom", "Underscore"], hole)
                        }
                        name => self.name(name, None),
                    }
                }
                None => {
                    // `pat <- e | alternatives`
                    let v = self.fresh_name("do");
                    let pat = act.child_rule("Expr").expect("a pattern").clone();
                    let mut alts = vec![self.case_alt(pat, rest)];
                    alts.extend(super::alternatives(&act).into_iter().cloned());
                    let block = self.rule("Block", alts);
                    let value = self.name(&v, None);
                    let ae = self.rule("AppExpr", vec![value]);
                    let value = self.app_expr(ae);
                    let (case, of) = (self.token("TEXT", "case"), self.token("TEXT", "of"));
                    let case = self.rule("Case", vec![case, value, of, block]);
                    let ae = self.rule("AppExpr", vec![case]);
                    rest = self.app_expr(ae);
                    self.name(&v, None)
                }
            };
            let next = match act.child_rule("TypeExpr").cloned() {
                Some(ty) => self.typed_lambda(param, ty, rest),
                None => self.lambda(vec![param], rest),
            };
            let bind = self.name(">>=", Some(ns));
            let ae = self.call(bind, vec![e, next]);
            rest = self.app_expr(ae);
        }
        rest
    }

    fn typed_lambda(&mut self, param: CstNode, ty: CstNode, body: CstNode) -> CstNode {
        let ty = self.simple(ty);
        let ty = self.wrap(&["OpExpr", "OpExprBase", "AppExpr"], ty);
        let mut lam = self.lambda(vec![param], body);
        let item = find_mut(&mut lam, "BindItem").expect("the lambda has a parameter");
        item.children.push(ty);
        lam
    }

    fn case_alt(&mut self, pat: CstNode, body: CstNode) -> CstNode {
        let ae = self.simple(pat);
        let pat = self.wrap(&["OpExpr", "OpExprBase", "AppExpr"], ae);
        let arrow = self.token("TEXT", "=>");
        let te = self.rule("TypeExpr", vec![body]);
        let rhs = self.rule("CaseRHS", vec![arrow, te]);
        self.rule("CaseAlt", vec![pat, rhs])
    }

    fn let_in(&mut self, block: CstNode, body: CstNode) -> CstNode {
        let te = match body.kind.as_str() {
            "TypeExpr" => body,
            _ => self.rule("TypeExpr", vec![body]),
        };
        let words = (self.token("TEXT", "let"), self.token("TEXT", "in"));
        let l = self.rule("Let", vec![words.0, block, words.1, te]);
        self.rule("Expr", vec![l])
    }

    /// Rewrite `n`; the `!e` in it go to the current scope.
    fn node(&mut self, n: CstNode) -> CstNode {
        if n.is_token {
            return n;
        }
        let outer = std::mem::replace(&mut self.at, n.span);
        let n = self.form(n);
        self.at = outer;
        n
    }

    fn form(&mut self, mut n: CstNode) -> CstNode {
        match n.kind.as_str() {
            "ParseRHS" | "CaseRHS" | "Lam" | "RunElabDecl" => {
                n.children = std::mem::take(&mut n.children)
                    .into_iter()
                    .map(|c| match c.kind.as_str() {
                        "TypeExpr" | "Expr" => self.scope(None, c),
                        _ => self.node(c),
                    })
                    .collect();
                n
            }
            "WithProblem" => {
                n.children = std::mem::take(&mut n.children)
                    .into_iter()
                    .map(|c| match c.kind.as_str() {
                        "BracketedExpr" => self.with_value(c),
                        _ => self.node(c),
                    })
                    .collect();
                n
            }
            "If" => {
                n.children = std::mem::take(&mut n.children)
                    .into_iter()
                    .map(|c| match c.kind.as_str() {
                        "TypeExpr" => self.scope(None, c),
                        _ => self.node(c),
                    })
                    .collect();
                n
            }
            "Expr" if n.child_rule("Let").is_some() => self.rewrite_let(n),
            "AppExpr" if n.child_rule("DoBlock").is_some() => {
                let mut n = self.children(n);
                // A qualified `do` became calls.
                match n.children.iter().position(|c| c.kind == "AppExpr") {
                    Some(i) => n.children.swap_remove(i),
                    None => n,
                }
            }
            "DoBlock" => self.rewrite_do(n),
            "OpExprBase" => {
                let n = self.prefix_operators(n);
                self.children(n)
            }
            "SimpleExpr" => self.simple_expr(n),
            "SimplerExpr" => self.simpler_expr(n),
            _ => self.children(n),
        }
    }

    /// `(e)` of a `with`, which is a scope of its own.
    fn with_value(&mut self, be: CstNode) -> CstNode {
        let outer = (std::mem::take(&mut self.bangs), self.ns.take());
        let be = self.node(be);
        let bangs = std::mem::take(&mut self.bangs);
        (self.bangs, self.ns) = outer;
        if bangs.is_empty() {
            return be;
        }
        let se = self.wrap(&["SimpleExpr", "SimplerExpr"], be);
        let ae = self.rule("AppExpr", vec![se]);
        let e = self.app_expr(ae);
        let e = self.bind(bangs, e);
        self.wrap(&["BracketedExpr", "TypeExpr"], e)
    }

    /// `let` blocks: the value of the first is in the scope of the `let`, and each other one is
    /// in the body of the one before.
    fn rewrite_let(&mut self, mut n: CstNode) -> CstNode {
        let l = n
            .children
            .iter_mut()
            .find(|c| c.kind == "Let")
            .expect("a `let`");
        let (Some(b), Some(te)) = (
            l.children.iter().position(|c| c.kind == "NonEmptyBlock"),
            l.children.iter().rposition(|c| c.kind == "TypeExpr"),
        ) else {
            return self.children(n);
        };
        let blocks: Vec<CstNode> = l.children[b]
            .find_all("LetBlock")
            .into_iter()
            .cloned()
            .collect();
        let body = l.children[te].clone();
        let mut blocks = blocks.into_iter();
        let mut done = vec![self.node(blocks.next().expect("a `let` has a binding"))];
        let ns = self.ns.take();
        let outer = std::mem::take(&mut self.bangs);
        // The bindings before the last `!e`, and those after it.
        let mut parts: Vec<(Vec<CstNode>, Vec<Bang>)> = Vec::new();
        for block in blocks {
            let block = self.node(block);
            let bangs = std::mem::take(&mut self.bangs);
            if !bangs.is_empty() {
                parts.push((std::mem::take(&mut done), bangs));
            }
            done.push(block);
        }
        let mut body = self.scope(None, body);
        while let Some((before, bangs)) = parts.pop() {
            let block = self.rule("NonEmptyBlock", std::mem::replace(&mut done, before));
            let inner = self.let_in(block, body);
            let inner = self.bind(bangs, inner);
            body = self.rule("TypeExpr", vec![inner]);
        }
        (self.bangs, self.ns) = (outer, ns);
        let l = n
            .children
            .iter_mut()
            .find(|c| c.kind == "Let")
            .expect("a `let`");
        l.children[b].children = done;
        l.children[te] = body;
        n
    }

    fn rewrite_do(&mut self, n: CstNode) -> CstNode {
        let Some(block) = n.child_rule("Block") else {
            return n;
        };
        let ns = n
            .child_rule("NsDo")
            .map(|t| t.collect_text().trim().trim_end_matches(".do").to_owned())
            .filter(|ns| ns != "Prelude");
        let acts: Vec<CstNode> = block.find_all("DoAct").into_iter().cloned().collect();
        self.do_of(ns, acts, n)
    }

    /// The `do` of the actions `acts`, which are not rewritten yet, in place of `n`.
    fn do_of(&mut self, ns: Option<String>, acts: Vec<CstNode>, mut n: CstNode) -> CstNode {
        let outer = (
            std::mem::take(&mut self.bangs),
            std::mem::replace(&mut self.ns, ns.clone()),
        );
        let mut done = Vec::new();
        for mut act in acts {
            let at = std::mem::replace(&mut self.at, act.span);
            if let Some(i) = act.children.iter().position(|c| c.kind == "NonEmptyBlock") {
                // Each binding is the scope of its value, before the rest of the `do`.
                let mut blocks = Vec::new();
                for lb in act.children[i].find_all("LetBlock") {
                    let lb = self.node(lb.clone());
                    let bangs = std::mem::take(&mut self.bangs);
                    if !bangs.is_empty() {
                        if !blocks.is_empty() {
                            done.push(self.let_act(std::mem::take(&mut blocks)));
                        }
                        for b in bangs {
                            done.push(self.bind_act(b));
                        }
                    }
                    blocks.push(lb);
                }
                done.push(self.let_act(blocks));
            } else {
                let last = act.children.iter().rposition(|c| c.kind == "Expr");
                act.children = std::mem::take(&mut act.children)
                    .into_iter()
                    .enumerate()
                    .map(|(i, c)| match c.kind.as_str() {
                        _ if Some(i) == last => self.scope(ns.clone(), c),
                        _ => self.node(c),
                    })
                    .collect();
                done.push(act);
            }
            self.at = at;
        }
        let result = match &ns {
            Some(ns) if !done.is_empty() => {
                let e = self.qualified_do(ns, done);
                let se = self.simple(e);
                n.kind = "AppExpr".to_owned();
                n.children = vec![se];
                n
            }
            _ => {
                let block = self.rule("Block", done);
                let word = self.token("TEXT", "do");
                n.children = vec![word, block];
                n
            }
        };
        (self.bangs, self.ns) = outer;
        result
    }

    fn let_act(&mut self, blocks: Vec<CstNode>) -> CstNode {
        let word = self.token("TEXT", "let");
        let block = self.rule("NonEmptyBlock", blocks);
        self.rule("DoAct", vec![word, block])
    }

    fn simple_expr(&mut self, n: CstNode) -> CstNode {
        let fields = n.child_rules("PostfixProj");
        if fields.is_empty() || fields.len() != n.children.len() {
            return self.children(n);
        }
        // `.f.g`
        let fields = fields.into_iter().cloned().collect();
        self.projection(fields)
    }

    /// `\r => r.f.g`
    fn projection(&mut self, fields: Vec<CstNode>) -> CstNode {
        let v = self.fresh_name("proj");
        let mut value = self.name(&v, None);
        value.children.extend(fields);
        let ae = self.rule("AppExpr", vec![value]);
        let body = self.app_expr(ae);
        let param = self.name(&v, None);
        let lam = self.lambda(vec![param], body);
        self.simple(lam)
    }

    /// The value of the quotation `n` (ADR 0323, section 5).
    fn quotation(&mut self, n: &CstNode) -> Option<CstNode> {
        let quotation = match quote::quotation(n, self.module, self.fixities)? {
            Ok(q) => q,
            Err(form) => return Some(self.not_quoted(&form)),
        };
        let values: Vec<(String, CstNode)> = quotation
            .unquoted
            .into_iter()
            .map(|e| (self.fresh_name("unquoted"), self.node(e)))
            .collect();
        let Some(mut te) = parse(&format!("quotation = {}\n", quotation.text))
            .ok()
            .and_then(|root| root.find_first("ParseRHS")?.child_rule("TypeExpr").cloned())
        else {
            return Some(self.not_quoted(&quote::Refused::of(n)));
        };
        self.place(&mut te, &values);
        Some(self.paren(te))
    }

    /// An expression that is reported as unsupported in the place of `form`.
    fn not_quoted(&mut self, form: &quote::Refused) -> CstNode {
        self.at = form.span;
        let mut form = self.rule(&format!("{} in a quotation", form.kind), Vec::new());
        form.span.start.offset = self.at.start.offset;
        self.wrap(&["SimpleExpr", "SimplerExpr"], form)
    }

    /// Moves the parsed `n` to the current place, with the names and the values of `values` for
    /// those of [`quote::unquoted`].
    fn place(&mut self, n: &mut CstNode, values: &[(String, CstNode)]) {
        n.span = self.at;
        n.span.start.offset = self.next;
        n.span.end.offset = self.next;
        self.next += 1;
        if n.is_token {
            if let Some(i) = quote::unquoted_name(&n.text) {
                values[i].0.clone_into(&mut n.text);
            }
        } else if n.kind == "SimplerExpr"
            && let Some(i) = quote::unquoted_value(&n.collect_text())
        {
            *n = values[i].1.clone();
        } else {
            for c in &mut n.children {
                self.place(c, values);
            }
        }
    }

    fn simpler_expr(&mut self, mut n: CstNode) -> CstNode {
        if let Some(value) = self.quotation(&n) {
            return self.inside(n, value);
        }
        if n.has_token("!")
            && let Some(se) = n.child_rule("SimpleExpr").cloned()
        {
            let se = self.node(se);
            let ae = self.rule("AppExpr", vec![se]);
            let e = self.app_expr(ae);
            let name = self.fresh_name("bang");
            let value = self.name(&name, None);
            self.bangs.push((name, e));
            return self.inside(n, value);
        }
        if n.child_rule("IdiomOpen").is_some()
            && let Some(e) = n.child_rule("Expr").cloned()
        {
            let open = n.child_rule("IdiomOpen").expect("checked").collect_text();
            let ns = open
                .trim()
                .strip_suffix(".[|")
                .map(|ns| ns.trim().to_owned());
            let e = self.node(e);
            return match self.idiom(ns.or_else(|| self.ns.clone()), &e) {
                Some(value) => self.inside(n, value),
                None => {
                    for c in &mut n.children {
                        if c.kind == "Expr" {
                            *c = e.clone();
                        }
                    }
                    n
                }
            };
        }
        if let Some(le) = n.child_rule("ListExpr").cloned()
            && n.child_rule("LBrack").is_some()
            && let Some(value) = self.list(le)
        {
            return self.inside(n, value);
        }
        if let Some(be) = n.child_rule("BracketedExpr").cloned() {
            let fields = be.child_rules("PostfixProj");
            if !fields.is_empty() {
                let fields = fields.into_iter().cloned().collect();
                let value = self.projection(fields);
                return self.inside(n, value);
            }
            if let Some(value) = self.tuple_section(&be) {
                let value = self.node(value);
                return self.inside(n, value);
            }
            if let (Some(iop), Some(e)) = (be.child_rule("IOperator"), be.child_rule("Expr"))
                && self.is_prefix(iop)
                && let Some(tree) = split_prefix(&be, (iop, e), self.fixities)
            {
                let value = self.simple_tree(tree);
                let value = self.node(value);
                return self.inside(n, value);
            }
        }
        if let Some(pure) = n
            .child_rule("Atom")
            .and_then(|a| a.child_rule("Name"))
            .filter(|name| name.collect_text().trim() == "pure")
            && let Some(ns) = self.ns.clone()
        {
            self.at = pure.span;
            let value = self.name("pure", Some(&ns));
            return self.inside(n, value);
        }
        self.children(n)
    }

    /// The `SimplerExpr` `n` with the contents of `value`, a `SimpleExpr`.
    fn inside(&mut self, mut n: CstNode, value: CstNode) -> CstNode {
        n.children = match only_child(&value, "SimplerExpr") {
            Some(sre) => sre.children.clone(),
            None => {
                let ae = self.rule("AppExpr", vec![value]);
                let e = self.app_expr(ae);
                vec![self.wrap(&["BracketedExpr", "TypeExpr"], e)]
            }
        };
        n
    }

    /// The range or comprehension `le`, rewritten, or `None` for a list of elements.
    fn list(&mut self, le: CstNode) -> Option<CstNode> {
        if le.child_rule("DoAct").is_some() {
            let mut acts = Vec::new();
            for mut act in le.child_rules("DoAct").into_iter().cloned() {
                self.at = act.span;
                if let [e] = &act.children[..]
                    && e.kind == "Expr"
                {
                    let ns = self.ns.clone();
                    let guard = self.name("guard", ns.as_deref());
                    let ae = self.call(guard, vec![e.clone()]);
                    act.children = vec![self.app_expr(ae)];
                }
                acts.push(act);
            }
            self.at = le.span;
            let e = le.child_rule("Expr")?.clone();
            let pure = self.name("pure", None);
            let ae = self.call(pure, vec![e]);
            let e = self.app_expr(ae);
            acts.push(self.rule("DoAct", vec![e]));
            let n = self.rule("DoBlock", Vec::new());
            let ns = self.ns.clone();
            let db = self.do_of(ns, acts, n);
            let ae = match db.kind.as_str() {
                "AppExpr" => db,
                _ => self.rule("AppExpr", vec![db]),
            };
            return Some(self.simple(ae));
        }
        let dots = le
            .children
            .iter()
            .position(|c| c.is_token && c.text == "..")?;
        let (before, after) = le.children.split_at(dots);
        let ends = after.iter().any(|c| c.kind == "Expr");
        let mut args: Vec<CstNode> = before
            .iter()
            .filter(|c| c.kind == "Expr")
            .cloned()
            .collect();
        let f = match (args.len(), ends) {
            (1, true) => "rangeFromTo",
            (_, true) => "rangeFromThenTo",
            (1, false) => "rangeFrom",
            (_, false) => "rangeFromThen",
        };
        args.extend(after.iter().filter(|c| c.kind == "Expr").cloned());
        let args = args.into_iter().map(|a| self.node(a)).collect();
        let f = self.name(f, None);
        let ae = self.call(f, args);
        Some(self.simple(ae))
    }

    /// The function that `(,)`, `(x, )` and the like stand for.
    fn tuple_section(&mut self, be: &CstNode) -> Option<CstNode> {
        let tuple = be
            .child_rule("Tuple")
            .and_then(|t| t.child_rule("NonEmptyTuple"))
            .or_else(|| be.child_rule("NonEmptyTuple"))?;
        let mut parts = vec![be.child_rule("TypeExpr").cloned()];
        for c in &tuple.children {
            match c.kind.as_str() {
                "Comma" => parts.push(None),
                "TypeExpr" => *parts.last_mut()? = Some(c.clone()),
                _ => {}
            }
        }
        if parts.iter().all(Option::is_some) {
            return None;
        }
        let mut params = Vec::new();
        let mut items = Vec::new();
        for part in parts {
            items.push(match part {
                Some(te) => te,
                None => {
                    let v = self.fresh_name("part");
                    params.push(self.name(&v, None));
                    let value = self.name(&v, None);
                    let ae = self.rule("AppExpr", vec![value]);
                    let e = self.app_expr(ae);
                    self.rule("TypeExpr", vec![e])
                }
            });
        }
        let value = self.tuple(items);
        let ae = self.rule("AppExpr", vec![value]);
        let body = self.app_expr(ae);
        let lam = self.lambda(params, body);
        Some(self.simple(lam))
    }

    /// The tuple of the `TypeExpr`s `items`.
    fn tuple(&mut self, items: Vec<CstNode>) -> CstNode {
        let mut items = items.into_iter();
        let first = items.next().expect("a tuple has parts");
        let mut rest = Vec::new();
        for te in items {
            let comma = self.token("TEXT", ",");
            rest.push(self.rule("Comma", vec![comma]));
            rest.push(te);
        }
        let rest = self.rule("NonEmptyTuple", rest);
        let rest = self.rule("Tuple", vec![rest]);
        let be = self.rule("BracketedExpr", vec![first, rest]);
        self.wrap(&["SimpleExpr", "SimplerExpr"], be)
    }

    /// A chain with an operator that is declared `prefix`, as calls and brackets.
    fn prefix_operators(&mut self, oeb: CstNode) -> CstNode {
        let Some(tree) = split_op_expr_base(&oeb, self.fixities) else {
            return oeb;
        };
        if !self.has_prefix(&tree) {
            return oeb;
        }
        let ae = self.app_tree(tree);
        self.rule("OpExprBase", vec![ae])
    }

    fn is_prefix(&self, op: &CstNode) -> bool {
        let op = operator(op);
        op != "-" && self.fixities.prefix.contains_key(&op)
    }

    fn has_prefix(&self, tree: &OpTree<'_>) -> bool {
        match tree {
            OpTree::Atom(_) => false,
            OpTree::Prefix { op, operand, .. } => self.is_prefix(op) || self.has_prefix(operand),
            OpTree::BinOp { lhs, rhs, .. } => self.has_prefix(lhs) || self.has_prefix(rhs),
        }
    }

    fn simple_tree(&mut self, tree: OpTree<'_>) -> CstNode {
        let ae = self.app_tree(tree);
        self.simple(ae)
    }

    /// `tree` as an `AppExpr`.
    fn app_tree(&mut self, tree: OpTree<'_>) -> CstNode {
        match tree {
            OpTree::Atom(n) if n.kind == "AppExpr" => n.clone(),
            OpTree::Atom(n) => {
                let se = self.simple(n.clone());
                self.rule("AppExpr", vec![se])
            }
            OpTree::Prefix { op, operand, .. } => {
                let name = operator(op);
                if self.is_prefix(op) {
                    let operand = self.simple_tree(*operand);
                    let at = std::mem::replace(&mut self.at, op.span);
                    let f = self.name(&name, None);
                    self.at = at;
                    return self.call(f, vec![operand]);
                }
                let operand = self.app_tree(*operand);
                let e = self.app_expr(operand);
                self.rule("AppExpr", vec![op.clone(), e])
            }
            OpTree::BinOp {
                op,
                op_node,
                lhs,
                rhs,
            } => {
                let l = self.app_tree(*lhs);
                let r = self.app_tree(*rhs);
                let tail = match op.as_str() {
                    "$" => {
                        let r = self.app_expr(r);
                        vec![self.token("TEXT", "$"), self.rule("TypeExpr", vec![r])]
                    }
                    "=" => {
                        let r = self.rule("OpExprBase", vec![r]);
                        vec![self.token("TEXT", "="), r]
                    }
                    _ => {
                        let r = self.app_expr(r);
                        vec![op_node.clone(), r]
                    }
                };
                let tail = self.rule("OpTail", tail);
                let oeb = self.rule("OpExprBase", vec![l, tail]);
                let e = self.wrap(&["Expr", "OpExpr"], oeb);
                let se = self.simple(e);
                self.rule("AppExpr", vec![se])
            }
        }
    }

    /// `[| e |]`, or `None` when the function of `e` has no name here.
    fn idiom(&mut self, ns: Option<String>, e: &CstNode) -> Option<CstNode> {
        let (f, args) = self.spine(e)?;
        let pure = self.name("pure", ns.as_deref());
        let ae = self.call(pure, vec![f]);
        let mut value = self.simple(ae);
        for a in args {
            let ap = self.name("<*>", ns.as_deref());
            let ae = self.call(ap, vec![value, a]);
            value = self.simple(ae);
        }
        Some(value)
    }

    /// The function and the arguments of the application `e`.
    fn spine(&mut self, e: &CstNode) -> Option<(CstNode, Vec<CstNode>)> {
        let Some(oeb) = e
            .child_rule("OpExpr")
            .and_then(|oe| oe.child_rule("OpExprBase"))
        else {
            return Some((self.simple(e.clone()), Vec::new()));
        };
        let tree = split_op_expr_base(oeb, self.fixities)?;
        self.tree_spine(tree)
    }

    fn tree_spine(&mut self, tree: OpTree<'_>) -> Option<(CstNode, Vec<CstNode>)> {
        match tree {
            OpTree::Atom(ae) => {
                let Some(f) = ae.child_rule("SimpleExpr") else {
                    return Some((self.simple(ae.clone()), Vec::new()));
                };
                let args = ae.child_rules("ArgExpr");
                let explicit = args
                    .iter()
                    .rev()
                    .take_while(|a| a.child_rule("SimpleExpr").is_some())
                    .count();
                let (named, args) = args.split_at(args.len() - explicit);
                let args: Vec<CstNode> = args
                    .iter()
                    .filter_map(|a| a.child_rule("SimpleExpr").cloned())
                    .collect();
                if !named.is_empty() {
                    let mut children = vec![f.clone()];
                    children.extend(named.iter().map(|a| (*a).clone()));
                    let ae = self.rule("AppExpr", children);
                    return Some((self.simple(ae), args));
                }
                let (f, mut all) = self.simple_spine(f)?;
                all.extend(args);
                Some((f, all))
            }
            OpTree::Prefix { op, operand, .. } => {
                let name = match operator(op).as_str() {
                    "-" => "negate".to_owned(),
                    op => op.to_owned(),
                };
                let operand = self.simple_tree(*operand);
                Some((self.name(&name, None), vec![operand]))
            }
            OpTree::BinOp { op, lhs, rhs, .. } if op == "$" => {
                let (f, mut args) = self.tree_spine(*lhs)?;
                args.push(self.simple_tree(*rhs));
                Some((f, args))
            }
            OpTree::BinOp {
                op,
                op_node,
                lhs,
                rhs,
            } => {
                if op == "=" {
                    return None;
                }
                let at = std::mem::replace(&mut self.at, op_node.span);
                let f = self.name(&op, None);
                self.at = at;
                Some((f, vec![self.simple_tree(*lhs), self.simple_tree(*rhs)]))
            }
        }
    }

    fn simple_spine(&mut self, se: &CstNode) -> Option<(CstNode, Vec<CstNode>)> {
        if let Some(e) = bracketed(se) {
            return self.spine(e);
        }
        if se.child_rule("PostfixProj").is_some() {
            // The function would be the last projection.
            return None;
        }
        let be = se
            .child_rule("SimplerExpr")
            .and_then(|sre| sre.child_rule("BracketedExpr"));
        let Some(tuple) = be
            .and_then(|be| be.child_rule("Tuple"))
            .and_then(|t| t.child_rule("NonEmptyTuple"))
        else {
            return Some((se.clone(), Vec::new()));
        };
        // `(x, y, z)` is `MkPair x (y, z)`.
        let mut items: Vec<CstNode> = be?.child_rules("TypeExpr").into_iter().cloned().collect();
        items.extend(tuple.child_rules("TypeExpr").into_iter().cloned());
        let first = items.remove(0);
        let rest = match items.len() {
            1 => {
                let te = items.remove(0);
                self.simple(te)
            }
            _ => self.tuple(items),
        };
        let [a, b] = ["part", "part"].map(|p| self.fresh_name(p));
        let mut parts = Vec::new();
        for v in [&a, &b] {
            let v = self.name(v, None);
            let ae = self.rule("AppExpr", vec![v]);
            let e = self.app_expr(ae);
            parts.push(self.rule("TypeExpr", vec![e]));
        }
        let pair = self.tuple(parts);
        let ae = self.rule("AppExpr", vec![pair]);
        let body = self.app_expr(ae);
        let params = vec![self.name(&a, None), self.name(&b, None)];
        let lam = self.lambda(params, body);
        let first = self.simple(first);
        Some((self.simple(lam), vec![first, rest]))
    }
}

fn find_mut<'n>(n: &'n mut CstNode, kind: &str) -> Option<&'n mut CstNode> {
    if !n.is_token && n.kind == kind {
        return Some(n);
    }
    n.children.iter_mut().find_map(|c| find_mut(c, kind))
}
