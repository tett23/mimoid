//! What a match without a matching arm does (ADR 0308): it raises the exception that Koka
//! raises, whose message names the module, the position and the definition.

use super::{ctor_symbol, typeck};
use mimoid::frontend_ir::FrontendExpr;
use mimoid_lang_common::ir::{CtorRegistry, make_con, str_lit, throw_expr};
use mimoid_lang_common::names::ModulePath;
use mimoid_lang_common::peghs::CstNode;
use std::collections::BTreeMap;

/// The place of a match and the name of its definition, as Koka writes them.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Place {
    location: String,
    definition: String,
}

/// The places of the matches of one module: of each `match`, and of each pattern of a `val`
/// or of a parameter.
#[derive(Debug, Default)]
pub(crate) struct Places {
    places: BTreeMap<typeck::Key, Place>,
    /// The offset of the start of each line, for Koka counts the bytes of a line.
    lines: BTreeMap<usize, usize>,
}

impl Places {
    /// The places of the matches in `root`, the source of `module`.
    pub(crate) fn of(root: &CstNode, module: &ModulePath) -> Self {
        let mut out = Self::default();
        out.collect_lines(root);
        out.collect(root, &module.0.join("/"), "");
        out
    }

    /// Raises the exception of the match `node` in Koka: `error-pattern(location, definition)`
    /// of `std/core/exn`.
    pub(crate) fn raise(
        &self,
        node: &CstNode,
        ctors: &mut CtorRegistry,
    ) -> Result<FrontendExpr, String> {
        let Some(Place {
            location,
            definition,
        }) = self.places.get(&typeck::key(node))
        else {
            let at = node.span.start;
            return Err(format!(
                "{}:{}: internal error: a match without a place",
                at.line, at.column
            ));
        };
        let exn = ModulePath::from_dotted("std/core/exn");
        let mut con = |name, fields: Vec<FrontendExpr>| {
            let (sym, tag) = ctor_symbol(&exn, name);
            ctors.register_fixed(sym.clone(), tag, fields.len());
            make_con(tag, sym, fields)
        };
        let info = con("ExnPattern", vec![str_lit(location), str_lit(definition)]);
        let message = format!("{location}: {definition}: pattern match failure");
        Ok(throw_expr(con("Exception", vec![str_lit(message), info])))
    }

    /// Everything before the first token of a line is a space of one byte, so that token gives
    /// the start of its line.
    fn collect_lines(&mut self, node: &CstNode) {
        let at = node.span.start;
        let start = (at.offset + 1).saturating_sub(at.column);
        let line = self.lines.entry(at.line).or_insert(start);
        *line = start.min(*line);
        for c in &node.children {
            self.collect_lines(c);
        }
    }

    /// The matches in `node`, which is in the definition `owner`.
    fn collect(&mut self, node: &CstNode, module: &str, owner: &str) {
        let name = |n: &CstNode| {
            n.child_rule("QIdentifier")
                .map(|q| q.collect_text().trim().to_owned())
        };
        let own = match node.kind.as_str() {
            "FunDecl" => name(node),
            "ValDecl" => node.child_rule("Binder").and_then(name),
            "LocalValDecl" => {
                let bound = node.child_rule("Pattern").and_then(bound_name);
                if bound.is_none() {
                    self.insert(node, node, module, owner);
                }
                bound
            }
            "HandlerOp" if node.has_token("val") => node.child_rule("QIdentifier").map(|q| {
                let at = q.span.start;
                format!(
                    "@value-{}-l{}-c{}",
                    q.collect_text().trim(),
                    at.line,
                    at.column
                )
            }),
            "MatchExpr" => {
                // The place of `lazy match` is that of `match`.
                let word = node.children.iter().find(|c| c.text == "match");
                self.insert(node, word.unwrap_or(node), module, owner);
                None
            }
            "ParNormal" => {
                if let Some(p) = node.child_rule("PatAtom") {
                    self.insert(p, p, module, owner);
                }
                None
            }
            _ => None,
        };
        let owner = own.as_deref().unwrap_or(owner);
        let followed = node.child_rule("StatementSeq").is_some();
        for c in &node.children {
            // Koka binds the value of a statement that another one follows to the name `_`.
            let owner = if followed && c.kind == "ExprStatement" {
                "_"
            } else {
                owner
            };
            self.collect(c, module, owner);
        }
    }

    fn insert(&mut self, node: &CstNode, at: &CstNode, module: &str, definition: &str) {
        let at = at.span.start;
        let column = at.offset + 1 - self.lines[&at.line];
        // Koka writes the column in at least two characters.
        let location = format!("{module}({},{column:>2})", at.line);
        let definition = definition.to_owned();
        self.places.insert(
            typeck::key(node),
            Place {
                location,
                definition,
            },
        );
    }
}

/// The name that the pattern of a `val` binds without a match: `x`, `x : t` and `(x)`.
fn bound_name(pattern: &CstNode) -> Option<String> {
    let atom = pattern.child_rule("PatAtom")?;
    if let [only] = atom.child_rules("NamedPattern")[..]
        && atom.has_token("(")
        && !atom.children.iter().any(|c| c.kind == "ConTok")
        && only.child_rule("Identifier").is_none()
    {
        return bound_name(only.child_rule("Pattern")?);
    }
    if atom.child_rule("Pattern").is_some() {
        return None;
    }
    Some(
        atom.child_rule("QIdentifier")?
            .collect_text()
            .trim()
            .to_owned(),
    )
}
