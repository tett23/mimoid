//! Rewrites the syntax that an extension gives another meaning (ADR 0183).
//!
//! - `OverloadedLists`: `[a, b]` becomes `fromListN 2 [a, b]`, `[a ..]` becomes
//!   `fromList [a ..]`, and the pattern `[p, q]` becomes `(toList -> [p, q])`.
//!
//! The rewritten trees use the scope [`SCOPE`], which no source can name.

use crate::extensions::ExtensionSet;
use mimoid_lang_common::peghs::{CstNode, Pos, Span};

/// The qualifier of the names that the rewritten trees use.
pub(crate) const SCOPE: &str = "MimoidDerive.Syntax";

const PAREN: &str = "BracketedExpr";

/// The offsets of new nodes start here: a node is known by its offsets.
const NEW_OFFSETS: usize = 1 << 40;

/// The extensions that rewrite a tree, and the module that the rewritten tree uses.
const MODULES: [(&str, &str); 1] = [("OverloadedLists", "GHC.IsList")];

/// The modules that a source with these extensions uses without an import.
pub(crate) fn implied_modules(ext: &ExtensionSet) -> impl Iterator<Item = &'static str> + '_ {
    MODULES
        .iter()
        .filter(|(name, _)| ext.is_on(name))
        .map(|(_, module)| *module)
}

pub(crate) fn rewrite(root: &mut CstNode, ext: &ExtensionSet) -> Result<(), String> {
    let mut sugar = Sugar {
        lists: ext.is_on("OverloadedLists"),
        count: 0,
        at: Pos::default(),
    };
    if sugar.lists {
        sugar.node(root, false)?;
    }
    Ok(())
}

struct Sugar {
    lists: bool,
    /// The number of new nodes.
    count: usize,
    /// The place of the syntax that is rewritten.
    at: Pos,
}

impl Sugar {
    /// Rewrites `n`, which is in a pattern if `is_pat`.
    fn node(&mut self, n: &mut CstNode, is_pat: bool) -> Result<(), String> {
        let binds = n.has_token("<-");
        // `pattern P = [a]` is a pattern and an expression, which are no longer the same.
        if self.lists
            && n.kind == "PatternSynAt"
            && n.has_token("=")
            && let Some(rhs) = n.child_rule("Expr").filter(|e| has_list(e))
        {
            let mut e = rhs.clone();
            self.renumber(&mut e);
            self.node(&mut e, false)?;
            n.children.push(e);
        }
        let mut is_first = true;
        for c in n.children.iter_mut().filter(|c| !c.is_token) {
            let first = std::mem::replace(&mut is_first, false);
            let c_is_pat = match n.kind.as_str() {
                "FunBindAt" | "CaseAltAt" => first,
                "CasesAltAt" => c.kind == "SimpleExpr",
                "LamExpr" => c.kind == "LamPat",
                "ViewPat" => !first,
                "Guard" | "PatBindStmt" | "ListQual" => first && binds,
                "PatternSynAt" => c.kind == "Expr",
                _ => is_pat,
            };
            if !(n.kind == "PatternSynAt" && c.span.start.offset >= NEW_OFFSETS) {
                self.node(c, c_is_pat)?;
            }
        }
        if self.lists && matches!(n.kind.as_str(), "SimpleExpr" | "LamPat") {
            self.list(n, is_pat || n.kind == "LamPat");
        }
        Ok(())
    }

    fn list(&mut self, se: &mut CstNode, is_pat: bool) {
        let Some(at) = se.children.iter().position(|c| c.kind == "ListExpr") else {
            return;
        };
        let le = &se.children[at];
        if le.has_token("|") {
            return;
        }
        self.at = se.span.start;
        let length = (!le.has_token("..")).then(|| le.child_rules("Expr").len());
        let list = std::mem::take(&mut se.children);
        let list = self.rule("SimpleExpr", list);
        se.children = vec![if is_pat {
            let to_list = self.name("toList");
            let to_list = self.apply(vec![to_list]);
            let list = self.apply(vec![list]);
            let view = self.rule("ViewPat", vec![to_list, list]);
            self.rule(PAREN, vec![view])
        } else {
            let call = match length {
                Some(n) => vec![
                    self.name("fromListN"),
                    self.literal("IntLit", n.to_string()),
                    list,
                ],
                None => vec![self.name("fromList"), list],
            };
            let call = self.apply(call);
            self.rule(PAREN, vec![call])
        }];
    }

    fn new_node(&mut self, is_token: bool, kind: &str, text: String) -> CstNode {
        self.count += 1;
        let at = Pos {
            offset: NEW_OFFSETS + self.count,
            ..self.at
        };
        CstNode {
            is_token,
            kind: kind.to_owned(),
            label: None,
            text,
            span: Span { start: at, end: at },
            children: Vec::new(),
        }
    }

    /// Makes a copied `n` differ from the original.
    fn renumber(&mut self, n: &mut CstNode) {
        self.count += 1;
        n.span.start.offset = NEW_OFFSETS + self.count;
        n.span.end.offset = NEW_OFFSETS + self.count;
        for c in &mut n.children {
            self.renumber(c);
        }
    }

    fn rule(&mut self, kind: &str, children: Vec<CstNode>) -> CstNode {
        let mut n = self.new_node(false, kind, String::new());
        n.children = children;
        n
    }

    fn token(&mut self, kind: &str, text: String) -> CstNode {
        let t = self.new_node(true, "TEXT", text);
        self.rule(kind, vec![t])
    }

    fn name(&mut self, name: &str) -> CstNode {
        let id = self.token("QVarId", format!("{SCOPE}.{name}"));
        let name = self.rule("QName", vec![id]);
        self.rule("SimpleExpr", vec![name])
    }

    fn literal(&mut self, kind: &str, text: String) -> CstNode {
        let lit = self.token(kind, text);
        let lit = self.rule("Literal", vec![lit]);
        self.rule("SimpleExpr", vec![lit])
    }

    /// The `Expr` of an application.
    fn apply(&mut self, terms: Vec<CstNode>) -> CstNode {
        ["AppExpr", "NegTerm", "OpExpr", "Expr"]
            .into_iter()
            .fold(terms, |children, kind| vec![self.rule(kind, children)])
            .remove(0)
    }
}

fn has_list(n: &CstNode) -> bool {
    n.kind == "ListExpr" || n.children.iter().any(has_list)
}
