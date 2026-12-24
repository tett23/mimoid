//! Each name has one definition in its scope, and the equations of a function are together with
//! the same number of arguments (ADR 0272).

use crate::infer::{R, funbind_head, name_of, text, visit_pattern_vars};
use crate::lower::located;
use mimoid_lang_common::peghs::CstNode;
use std::collections::{BTreeMap, BTreeSet};

/// The names of one scope.
#[derive(Default)]
struct Names(BTreeSet<String>);

impl Names {
    fn define(&mut self, name: String, node: &CstNode) -> R<()> {
        if self.0.contains(&name) {
            return Err(located(node, &format!("'{name}' is defined twice")));
        }
        self.0.insert(name);
        Ok(())
    }

    fn sign(&mut self, name: String, node: &CstNode) -> R<()> {
        if self.0.contains(&name) {
            return Err(located(node, &format!("'{name}' has two type signatures")));
        }
        self.0.insert(name);
        Ok(())
    }
}

/// Fails if `vars`, the variables of one set of patterns, have a name twice.
pub(crate) fn check_pattern_vars<'a>(vars: impl IntoIterator<Item = &'a String>) -> R<()> {
    let mut seen = BTreeSet::new();
    for v in vars {
        if !seen.insert(v) {
            return Err(format!("the patterns bind '{v}' twice"));
        }
    }
    Ok(())
}

/// Checks the methods in the body of an instance or a class.
pub(crate) fn check_body(body: &CstNode) -> R<()> {
    let block = body.child_rule("BlockAfter");
    check_scope(&block.map(|b| b.child_rules("TopDecl")).unwrap_or_default())
}

/// Checks the declarations of a `let` or a `where`.
pub(crate) fn check_scope(decls: &[&CstNode]) -> R<()> {
    check_values(decls, &mut Names::default(), None)
}

/// Checks the declarations of a module. With `repeats_fields` (`DuplicateRecordFields`), several
/// types may have a field of one name.
pub(crate) fn check_module(decls: &[&CstNode], repeats_fields: bool) -> R<()> {
    let mut types = BTreeSet::new();
    let mut ctors = Names::default();
    let mut ctor_sigs = Names::default();
    for td in decls {
        let head = ["DataDecl", "NewtypeDecl", "TypeDecl"]
            .iter()
            .find_map(|k| td.child_rule(k))
            .or_else(|| td.child_rule("ClassDecl")?.child_rule("ClassBody"));
        if let Some(head) = head {
            if let Some(id) = head.child_rule("ConId")
                && !types.insert(text(id))
            {
                let e = format!("type '{}' is defined twice", text(id));
                return Err(located(id, &e));
            }
            let mut params = Names::default();
            for p in head.child_rules("TyParam") {
                if let Some(v) = p.child_rule("VarId") {
                    params.define(text(v), v)?;
                }
            }
            for c in head.child_rules("ConDef") {
                if let Some(id) = c.child_rule("ConId") {
                    ctors.define(text(id), id)?;
                }
            }
        }
        if let Some(ps) = pattern_synonym(td)
            && let Some(id) = ps.child_rule("ConId")
        {
            if ps.child_rule("TypeExpr").is_some() {
                ctor_sigs.sign(text(id), id)?;
            } else {
                ctors.define(text(id), id)?;
            }
        }
    }
    check_values(decls, &mut Names::default(), Some(repeats_fields))
}

fn pattern_synonym(td: &CstNode) -> Option<&CstNode> {
    td.child_rule("PatternSynDecl")?.child_rule("PatternSynAt")
}

/// Defines the values that `decls` bind. `module` has a value for the declarations of a module:
/// whether several types may have a field of one name.
fn check_values(decls: &[&CstNode], values: &mut Names, module: Option<bool>) -> R<()> {
    let mut fields = BTreeSet::new();
    let mut sigs = Names::default();
    // The function whose equations may go on, and the number of its arguments.
    let mut open: Option<(String, usize)> = None;
    for d in decls {
        if let Some(fb) = d.child_rule("FunBind") {
            let Some((name, arity)) = funbind_head(fb) else {
                open = None;
                let mut vars = BTreeMap::new();
                visit_pattern_vars(fb, &mut |name, node| {
                    vars.entry(name).or_insert(node);
                });
                for (name, node) in vars {
                    values.define(name, node)?;
                }
                continue;
            };
            match &open {
                Some((n, a)) if *n == name => {
                    if *a != arity {
                        let e = format!(
                            "the equations of '{name}' have different numbers of arguments"
                        );
                        return Err(located(fb, &e));
                    }
                }
                _ => {
                    values.define(name.clone(), fb)?;
                    open = (arity > 0).then_some((name, arity));
                }
            }
            continue;
        }
        open = None;
        if let Some(ts) = d.child_rule("TypeSig") {
            for v in ts.child_rules("VarName") {
                sigs.sign(name_of(v), v)?;
            }
        } else if let Some(repeats_fields) = module {
            if !repeats_fields {
                fields.clear();
            }
            declared_values(d, values, &mut fields)?;
        }
    }
    Ok(())
}

/// Defines the values that the declaration `td` of a module makes besides bindings. `known` has
/// the fields that a type may have again.
fn declared_values(td: &CstNode, values: &mut Names, known: &mut BTreeSet<String>) -> R<()> {
    if let Some(dd) = td
        .child_rule("DataDecl")
        .or_else(|| td.child_rule("NewtypeDecl"))
    {
        // The constructors of one type may share a field.
        let mut fields = BTreeMap::new();
        for c in dd.child_rules("ConDef") {
            let mut own = Names::default();
            for f in c.child_rules("FieldDecl") {
                for v in f.child_rules("VarId") {
                    own.define(text(v), v)?;
                    fields.entry(text(v)).or_insert(v);
                }
            }
        }
        for (name, node) in fields {
            if known.insert(name.clone()) {
                values.define(name, node)?;
            }
        }
    } else if let Some(ba) = td
        .child_rule("ClassDecl")
        .and_then(|c| c.child_rule("ClassBody")?.child_rule("BlockAfter"))
    {
        for ts in ba.child_rules("TopDecl") {
            for v in ts
                .child_rule("TypeSig")
                .map(|ts| ts.child_rules("VarName"))
                .unwrap_or_default()
            {
                values.define(name_of(v), v)?;
            }
        }
    } else if let Some(v) = td
        .child_rule("ForeignDecl")
        .and_then(|f| f.child_rule("ForeignImport")?.child_rule("VarName"))
    {
        values.define(name_of(v), v)?;
    } else if let Some(args) = pattern_synonym(td).and_then(|ps| ps.child_rule("PatternSynArgs")) {
        for v in args.child_rules("VarId") {
            values.define(text(v), v)?;
        }
        let params: Vec<String> = args
            .child_rules("SimpleExpr")
            .into_iter()
            .filter_map(|se| se.child_rule("QName").map(name_of))
            .collect();
        check_pattern_vars(&params)?;
    }
    Ok(())
}
