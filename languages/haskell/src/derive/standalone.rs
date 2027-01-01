//! `deriving instance Context => Class Type` (ADR 0221).

use super::{
    Derived, STANDALONE, Stock, VIA_ANYCLASS, VIA_NEWTYPE, derive, functor, place_at, shape, text,
};
use crate::extensions::ExtensionSet;
use crate::infer::{declared_fixities, top_decls};
use crate::types::base_of;
use mimoid_lang_common::peghs::CstNode;
use std::collections::BTreeMap;

const DECL: &str = "StandaloneDeriv";

/// A module with the declarations of types.
pub(crate) struct Module<'a> {
    pub(crate) root: &'a CstNode,
    /// Enabled extensions of the module.
    pub(crate) extensions: &'a ExtensionSet,
}

/// The modules of a program by name.
pub(crate) type Modules<'a> = BTreeMap<&'a str, Module<'a>>;

pub(crate) fn has_standalone(root: &CstNode) -> bool {
    top_decls(root)
        .iter()
        .any(|td| td.child_rule(DECL).is_some())
}

/// The module `name` with an instance in the place of each standalone declaration.
pub(crate) fn add_standalone_instances(
    name: &str,
    modules: &Modules<'_>,
    parse_fn: &mut dyn FnMut(&str) -> Result<CstNode, String>,
) -> Result<CstNode, String> {
    let mut root = modules[name].root.clone();
    // The offsets tell the nodes apart, so those of the generated code come after all others.
    let mut next = last_offset(&root) + 1;
    let Some(block) = root
        .children
        .iter_mut()
        .find(|c| !c.is_token && c.kind == "Block")
    else {
        return Ok(root);
    };
    for td in &mut block.children {
        let Some(sd) = td.child_rule(DECL) else {
            continue;
        };
        let body = instance(name, sd, modules, parse_fn, &mut next)
            .map_err(|e| crate::infer::at_place(crate::infer::place(sd), &e))?;
        for c in td.children.iter_mut().filter(|c| c.kind == DECL) {
            "InstanceDecl".clone_into(&mut c.kind);
            c.children = vec![body.clone()];
        }
    }
    Ok(root)
}

fn last_offset(n: &CstNode) -> usize {
    let own = n.span.end.offset;
    n.children.iter().map(last_offset).fold(own, usize::max)
}

/// The body of the instance: the head as the source has it, and the generated methods.
fn instance(
    here: &str,
    sd: &CstNode,
    modules: &Modules<'_>,
    parse_fn: &mut dyn FnMut(&str) -> Result<CstNode, String>,
    next: &mut usize,
) -> Result<CstNode, String> {
    let mut body = sd.child_rule("InstBody").ok_or("bad deriving")?.clone();
    if body.child_rule("BlockAfter").is_some() {
        return Err("a standalone 'deriving' has no methods".to_owned());
    }
    let class = text(body.child_rule("QConId").ok_or("bad deriving")?);
    let atoms = body.child_rules("TypeAtom");
    let ty = atoms.last().copied().and_then(type_name).ok_or_else(|| {
        format!("a standalone 'deriving {class}' needs a data type or a newtype as its last type")
    })?;
    let (owner, prefix) = find_type(here, &ty, modules)?;
    let decls = top_decls(modules[owner.as_str()].root);
    let dd = data_decl(&decls, base_of(&ty)).ok_or("internal: no data declaration")?;
    let fixities: BTreeMap<_, _> = declared_fixities(&decls).into_iter().collect();
    let synonyms = functor::synonyms(&decls);
    let shape = shape(dd, &fixities, &synonyms).ok_or("bad data declaration")?;
    let strategy = sd.child_rule("DerivingStrategy").map(text);
    let stock = Stock {
        dd,
        shape: &shape,
        synonyms: &synonyms,
        fixities: &fixities,
        module: &owner,
        strict_data: modules[owner.as_str()].extensions.is_on("StrictData"),
        derive_any_class: modules[here].extensions.is_on("DeriveAnyClass"),
        args: atoms.last().copied().map(type_args),
    };
    body.children.push(super::rule_node(STANDALONE, sd.span));
    match derive(base_of(&class), strategy.as_deref(), &stock)? {
        Derived::Newtype => body.children.push(super::rule_node(VIA_NEWTYPE, sd.span)),
        Derived::AnyClass => body.children.push(super::rule_node(VIA_ANYCLASS, sd.span)),
        // Every type has the instance (ADR 0190).
        Derived::Nothing => {
            return Err(format!("every type has the instance of '{class}' already"));
        }
        Derived::Code(code) => {
            // Only the methods are used. The head is that of any instance.
            let (_, methods) = code.split_once('\n').unwrap_or((&code, ""));
            let methods = if prefix.is_empty() {
                methods.to_owned()
            } else {
                qualify(methods, &shape.ctors, &prefix)
            };
            let src = format!("instance {0}Show {0}Int where\n{methods}", super::P);
            let mut parsed = parse_fn(&src).map_err(|e| format!("derived instance: {e}\n{src}"))?;
            super::shift(&mut parsed, *next);
            *next = last_offset(&parsed) + 1;
            place_at(&mut parsed, sd.span.start);
            let generated = top_decls(&parsed)
                .first()
                .and_then(|td| td.child_rule("InstanceDecl"))
                .and_then(|d| d.child_rule("InstBody"))
                .cloned();
            let block = generated
                .into_iter()
                .flat_map(|b| b.children.clone())
                .filter(|c| c.kind == "BlockAfter");
            body.children.extend(block);
        }
    }
    Ok(body)
}

/// The type constructor at the head of a type.
fn type_name(atom: &CstNode) -> Option<String> {
    if let Some(q) = atom.child_rule("QConId") {
        return Some(text(q));
    }
    match atom.child_rules("TypeExpr")[..] {
        [te] => match te.child_rules("TypeApp")[..] {
            [ta] => ta.child_rule("TypeAtom").and_then(type_name),
            _ => None,
        },
        _ => None,
    }
}

/// The arguments of the type constructor at the head of a type, as in the source.
fn type_args(atom: &CstNode) -> Vec<String> {
    if atom.child_rule("QConId").is_some() {
        return Vec::new();
    }
    let app = match atom.child_rules("TypeExpr")[..] {
        [te] => te.child_rule("TypeApp"),
        _ => None,
    };
    let atoms = app.map(|ta| ta.child_rules("TypeAtom")).unwrap_or_default();
    match atoms.split_first() {
        Some((first, [])) => type_args(first),
        Some((_, args)) => args.iter().map(|a| text(a)).collect(),
        None => Vec::new(),
    }
}

fn data_decl<'a>(decls: &[&'a CstNode], name: &str) -> Option<&'a CstNode> {
    let name = name.trim_matches(['(', ')'].as_slice());
    decls.iter().find_map(|td| {
        let dd = td
            .child_rule("DataDecl")
            .or_else(|| td.child_rule("NewtypeDecl"))?;
        let found = text(dd.child_rule("ConId")?);
        (found.trim_matches(['(', ')'].as_slice()) == name).then_some(dd)
    })
}

/// The module that declares the type `ty`, as the module `here` calls it, and the qualifier of
/// its constructors there. The inference resolves the names again, so a wrong module is an error
/// and not another instance.
fn find_type(here: &str, ty: &str, modules: &Modules<'_>) -> Result<(String, String), String> {
    let base = base_of(ty);
    let qualifier = ty[..ty.len() - base.len()].trim_end_matches('.');
    if (qualifier.is_empty() || qualifier == here)
        && data_decl(&top_decls(modules[here].root), base).is_some()
    {
        return Ok((here.to_owned(), String::new()));
    }
    let imports = imports(modules[here].root);
    let owner = imports
        .iter()
        .filter(|i| {
            let named = if qualifier.is_empty() {
                !i.qualified
            } else {
                i.alias == qualifier
            };
            named && i.shows_type(base)
        })
        .find_map(|i| declaring_module(&i.module, base, modules, &mut Vec::new()))
        .ok_or_else(|| format!("'{ty}' is not a data type or a newtype in scope"))?;
    let decls = top_decls(modules[owner.as_str()].root);
    let ctors: Vec<String> = data_decl(&decls, base)
        .map(|dd| dd.child_rules("ConDef"))
        .unwrap_or_default()
        .iter()
        .filter_map(|cd| cd.child_rule("ConId").map(text))
        .collect();
    imports
        .iter()
        .filter(|i| i.shows_constructors(base, &ctors))
        .filter(|i| {
            declaring_module(&i.module, base, modules, &mut Vec::new()).as_ref() == Some(&owner)
        })
        .map(|i| match i.qualified {
            true => format!("{}.", i.alias),
            false => String::new(),
        })
        .min()
        .map(|prefix| (owner, prefix))
        .ok_or_else(|| format!("the constructors of '{ty}' are not all in scope"))
}

/// The module that declares the type `name` that `module` has, itself or by its imports.
fn declaring_module(
    module: &str,
    name: &str,
    modules: &Modules<'_>,
    seen: &mut Vec<String>,
) -> Option<String> {
    if seen.iter().any(|m| m == module) {
        return None;
    }
    seen.push(module.to_owned());
    let root = modules.get(module)?.root;
    if data_decl(&top_decls(root), name).is_some() {
        return Some(module.to_owned());
    }
    imports(root)
        .iter()
        .filter(|i| i.shows_type(name))
        .find_map(|i| declaring_module(&i.module, name, modules, seen))
}

struct Import {
    module: String,
    alias: String,
    qualified: bool,
    hiding: bool,
    /// The names of the list, each with its sub-names; `..` stands for all.
    items: Option<Vec<(String, Vec<String>)>>,
}

impl Import {
    fn shows_type(&self, name: &str) -> bool {
        match &self.items {
            Some(items) if !self.hiding => items.iter().any(|(n, _)| n == name),
            _ => true,
        }
    }

    fn shows_constructors(&self, name: &str, ctors: &[String]) -> bool {
        match &self.items {
            None => true,
            Some(items) if self.hiding => !items.iter().any(|(n, _)| ctors.contains(n)),
            Some(items) => {
                items
                    .iter()
                    .filter(|(n, _)| n == name)
                    .any(|(_, subs)| match &subs[..] {
                        [all] if all == ".." => true,
                        subs => ctors.iter().all(|c| subs.contains(c)),
                    })
            }
        }
    }
}

fn imports(root: &CstNode) -> Vec<Import> {
    let mut out: Vec<Import> = top_decls(root)
        .iter()
        .filter_map(|td| td.child_rule("ImportDecl"))
        .filter_map(|d| {
            let names: Vec<String> = d.child_rules("ModId").into_iter().map(text).collect();
            let spec = d.child_rule("ImportSpec");
            Some(Import {
                module: names.first()?.clone(),
                alias: names.last()?.clone(),
                qualified: d.has_token("qualified"),
                hiding: spec.is_some_and(|s| s.has_token("hiding")),
                items: spec.map(|s| s.child_rules("ImportItem").into_iter().map(item).collect()),
            })
        })
        .collect();
    if out.iter().all(|i| i.module != "Prelude") {
        out.push(Import {
            module: "Prelude".to_owned(),
            alias: "Prelude".to_owned(),
            qualified: false,
            hiding: false,
            items: None,
        });
    }
    out
}

fn item(n: &CstNode) -> (String, Vec<String>) {
    let bare = |s: String| s.trim_matches(['(', ')', ' '].as_slice()).to_owned();
    let name = n.child_rule("Name").map(text).unwrap_or_default();
    let mut subs: Vec<String> = n
        .child_rules("ImportSub")
        .into_iter()
        .map(|s| bare(text(s)))
        .collect();
    if n.has_token("..") {
        subs = vec!["..".to_owned()];
    }
    (bare(name), subs)
}

/// `code` with `prefix` before each of the constructors `ctors`, except in strings.
fn qualify(code: &str, ctors: &[(String, usize, Vec<String>)], prefix: &str) -> String {
    let is_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '\'' | '#');
    let mut out = String::with_capacity(code.len());
    let mut rest = code;
    let mut last = ' ';
    while let Some(c) = rest.chars().next() {
        let mut end = c.len_utf8();
        if c == '"' {
            let mut escaped = false;
            let close = rest[1..].find(|c| {
                let closes = c == '"' && !escaped;
                escaped = c == '\\' && !escaped;
                closes
            });
            end = close.map_or(rest.len(), |i| i + 2);
        } else if !is_name(last) && last != '.' {
            let ctor = ctors.iter().map(|(n, ..)| n.as_str()).find(|n| {
                let after = rest.strip_prefix(n);
                after.is_some_and(|a| n.ends_with(')') || !a.starts_with(is_name))
            });
            if let Some(n) = ctor {
                end = n.len();
                match n.strip_prefix('(') {
                    Some(op) => out.push_str(&format!("({prefix}{op}")),
                    None => out.push_str(&format!("{prefix}{n}")),
                }
                last = 'a';
                rest = &rest[end..];
                continue;
            }
        }
        out.push_str(&rest[..end]);
        last = rest[..end].chars().next_back().unwrap_or(' ');
        rest = &rest[end..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qualifies_constructors_outside_strings() {
        let ctors = [("A", 1), ("(:+)", 2), ("AB", 0)]
            .map(|(n, k)| (n.to_owned(), k, Vec::new()))
            .to_vec();
        let code = "f (A a0) = P.A \"A \\\" A\" AB\ng ((:+) a0 a1) = xA";
        assert_eq!(
            qualify(code, &ctors, "M."),
            "f (M.A a0) = P.A \"A \\\" A\" M.AB\ng ((M.:+) a0 a1) = xA"
        );
    }
}
