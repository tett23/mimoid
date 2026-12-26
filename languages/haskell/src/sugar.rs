//! Rewrites the syntax that an extension gives another meaning (ADR 0183).
//!
//! - `OverloadedLists`: `[a, b]` becomes `fromListN 2 [a, b]`, `[a ..]` becomes
//!   `fromList [a ..]`, and the pattern `[p, q]` becomes `(toList -> [p, q])`.
//! - `StaticPointers`: `static e` becomes a use of `fromStaticPtr` with the place of `static`.
//!
//! The rewritten trees use the scope [`SCOPE`], which no source can name.

use crate::extensions::ExtensionSet;
use crate::infer::text;
use mimoid_lang_common::peghs::{CstNode, Pos, Span};

/// The qualifier of the names that the rewritten trees use.
pub(crate) const SCOPE: &str = "MimoidDerive.Syntax";

/// The node in an argument of `static`, whose expression must not use local variables.
pub(crate) const STATIC_BODY: &str = "StaticBody";

const PAREN: &str = "BracketedExpr";

/// The offsets of new nodes start here: a node is known by its offsets.
const NEW_OFFSETS: usize = 1 << (usize::BITS - 2);

/// The extensions that rewrite a tree, and the module that the rewritten tree uses.
const MODULES: [(&str, &str); 2] = [
    ("OverloadedLists", "GHC.IsList"),
    ("StaticPointers", "GHC.StaticPtr.Internal"),
];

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
        statics: ext.is_on("StaticPointers"),
        module: root
            .child_rule("ModId")
            .map_or_else(|| "Main".to_owned(), text),
        count: 0,
        static_count: 0,
        at: Pos::default(),
    };
    if sugar.lists || sugar.statics {
        sugar.node(root, false)?;
    }
    Ok(())
}

struct Sugar {
    lists: bool,
    statics: bool,
    module: String,
    /// The number of new nodes.
    count: usize,
    static_count: usize,
    /// The place of the syntax that is rewritten.
    at: Pos,
}

impl Sugar {
    /// Rewrites `n`, which is in a pattern if `is_pat`.
    fn node(&mut self, n: &mut CstNode, is_pat: bool) -> Result<(), String> {
        if self.statics
            && matches!(n.kind.as_str(), "VarId" | "QVarId" | "TyParam")
            && text(n) == "static"
        {
            let Pos { line, column, .. } = n.span.start;
            return Err(format!(
                "{line}:{column}: 'static' needs an expression after it: it is a keyword with StaticPointers"
            ));
        }
        if self.statics && !is_pat && n.kind == "AppExpr" {
            self.static_form(n)?;
        }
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

    /// `static e x` is `(static e) x`.
    fn static_form(&mut self, app: &mut CstNode) -> Result<(), String> {
        let is_static = |c: &CstNode| c.kind == "SimpleExpr" && text(c) == "static";
        if !app.children.first().is_some_and(is_static)
            || app.children.get(1).is_none_or(|c| c.kind != "SimpleExpr")
        {
            return Ok(());
        }
        let word = app.children.remove(0);
        self.at = word.span.start;
        let body = app.children.remove(0);
        let Span { start, end } = body.span;
        let body = self.apply(vec![body]);
        let mark = self.rule(STATIC_BODY, Vec::new());
        let body = self.rule(PAREN, vec![body]);
        let body = self.rule("SimpleExpr", vec![mark, body]);
        self.static_count += 1;
        let info = vec![
            self.name("staticPtrAt"),
            self.literal("StrLit", format!("\"{}\"", self.module)),
            self.literal("IntLit", module_key(&self.module).to_string()),
            self.literal("IntLit", self.static_count.to_string()),
            self.literal("IntLit", start.line.to_string()),
            self.literal("IntLit", start.column.to_string()),
            body,
        ];
        let pointer = self.apply(info);
        let pointer = self.rule(PAREN, vec![pointer]);
        let pointer = self.rule("SimpleExpr", vec![pointer]);
        let call = vec![self.name("fromStaticPtr"), pointer];
        let call = self.apply(call);
        let call = self.rule(PAREN, vec![call]);
        let mut form = self.rule("SimpleExpr", vec![call]);
        form.span = Span {
            start: word.span.start,
            end,
        };
        app.children.insert(0, form);
        Ok(())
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

/// A number for the module `name` (FNV-1a), which is the first half of its static keys.
fn module_key(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}
