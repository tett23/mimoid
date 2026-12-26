//! `SPECIALIZE`: versions of functions and instances where the dictionaries of some constraints
//! are known (ADR 0201).

use super::{
    Given, Infer, Program, R, TyConv, TypeInfo, at_place, body_decls, display_ty, map_equalities,
    name_of, place, split_equalities, text,
};
use crate::infer::{LitTy, ValKind};
use crate::types::{Dict, Scheme, Ty, class_display, tuple};
use mimoid_lang_common::names::derived_symbol;
use mimoid_lang_common::peghs::CstNode;
use std::collections::BTreeMap;

/// A version of a function or an instance.
#[derive(Clone, Debug, Default)]
pub struct Version {
    /// The dictionary of each constraint, if the version knows it. The version takes the others
    /// as parameters.
    pub dicts: Vec<Option<Dict>>,
    /// The functions that `MIMOID_SPECIALIZE` uses in place of functions of the version, by the
    /// name of the function or the method: their symbol and arity.
    pub by: BTreeMap<String, (String, usize)>,
}

#[derive(Clone, Debug, Default)]
pub struct Versions {
    /// By the symbol of the function.
    pub functions: BTreeMap<String, Vec<Version>>,
    pub instances: BTreeMap<usize, Vec<Version>>,
}

impl Versions {
    pub(super) fn extend(&mut self, other: Versions) {
        self.functions.extend(other.functions);
        self.instances.extend(other.instances);
    }
}

/// The symbol of the version `i` of the function or the dictionary `sym`.
pub(crate) fn version_symbol(sym: &str, i: usize) -> String {
    derived_symbol(sym, &format!("spec{i}"))
}

impl Program {
    /// The version of `versions` that knows the most of `dicts`, and the dictionaries that it
    /// takes.
    pub(crate) fn version_for(
        &self,
        versions: Option<&Vec<Version>>,
        dicts: &[Dict],
    ) -> Option<(usize, Vec<Dict>)> {
        let versions = versions?;
        let none = BTreeMap::new();
        let dicts: Vec<Dict> = dicts.iter().map(|d| self.known_dict(d, &none)).collect();
        let known = |v: &Version| v.dicts.iter().flatten().count();
        let (i, version) = versions
            .iter()
            .enumerate()
            .filter(|(_, v)| {
                v.dicts.len() == dicts.len()
                    && std::iter::zip(&v.dicts, &dicts)
                        .all(|(a, b)| a.as_ref().is_none_or(|a| a == b))
            })
            .min_by_key(|(i, v)| (std::cmp::Reverse(known(v)), *i))?;
        let rest = std::iter::zip(&version.dicts, dicts)
            .filter(|(known, _)| known.is_none())
            .map(|(_, d)| d)
            .collect();
        Some((i, rest))
    }

    /// `d` with the dictionaries of `own` for its parameters. A superclass of a known instance
    /// is the dictionary itself.
    pub(crate) fn known_dict(&self, d: &Dict, own: &BTreeMap<String, Dict>) -> Dict {
        match d {
            Dict::Inst { inst, args } => Dict::Inst {
                inst: *inst,
                args: args.iter().map(|a| self.known_dict(a, own)).collect(),
            },
            Dict::Param(n) => own.get(n).unwrap_or(d).clone(),
            Dict::Rec { name, dict } => {
                let mut own = own.clone();
                own.remove(name);
                Dict::Rec {
                    name: name.clone(),
                    dict: Box::new(self.known_dict(dict, &own)),
                }
            }
            Dict::Super { dict, class, index } => match self.known_dict(dict, own) {
                // Another instance of the module can have a parameter of the same name, so the
                // instance may be of another class.
                Dict::Inst { inst, args } if self.instances[inst].class == *class => {
                    self.known_dict(&self.instances[inst].supers[*index], &context_dicts(&args))
                }
                dict => Dict::Super {
                    dict: Box::new(dict),
                    class: class.clone(),
                    index: *index,
                },
            },
            Dict::Symbol(_) | Dict::Natural(_) => d.clone(),
        }
    }
}

impl Program {
    /// The dictionary that has the methods of `d`, if that is of an instance through a newtype.
    /// A newtype that only contains itself has none.
    pub(crate) fn inside_newtypes(&self, d: &Dict) -> Option<Dict> {
        const MOST: usize = 100;
        let step = |d: &Dict| match d {
            Dict::Inst { inst, args } => {
                let via = self.instances[*inst].via.as_ref()?;
                Some(self.known_dict(&via.dict, &context_dicts(args)))
            }
            _ => None,
        };
        let mut last = step(d)?;
        for _ in 0..MOST {
            match step(&last) {
                Some(d) => last = d,
                None => return Some(last),
            }
        }
        None
    }
}

/// The dictionaries `args` by the names of the parameters for the context of an instance.
pub(crate) fn context_dicts(args: &[Dict]) -> BTreeMap<String, Dict> {
    let named = |(i, d): (usize, &Dict)| (format!("_ctx{i}"), d.clone());
    args.iter().enumerate().map(named).collect()
}

impl TypeInfo {
    /// The information for a version that has the dictionaries `own` for its parameters.
    pub(crate) fn with_dicts(&self, prog: &Program, own: &BTreeMap<String, Dict>) -> TypeInfo {
        let known = |d: &mut Dict| *d = prog.known_dict(d, own);
        let known_lit = |l: &mut LitTy| {
            if let LitTy::Dict(d) = l {
                known(d);
            }
        };
        let mut info = self.clone();
        let wild = info.wild_records.values_mut().flatten().map(|(_, o)| o);
        for o in info.occs.values_mut().chain(wild) {
            o.dicts.iter_mut().for_each(known);
        }
        info.lits.values_mut().for_each(known_lit);
        for d in info.dos.values_mut() {
            known(d);
        }
        for d in info.do_fails.values_mut() {
            known(d);
        }
        for d in info.enums.values_mut() {
            known(d);
        }
        for (l, d) in info.lit_pats.values_mut() {
            known_lit(l);
            known(d);
        }
        for (a, b) in info.str_lit_pats.values_mut() {
            known(a);
            known(b);
        }
        info
    }
}

impl Infer<'_> {
    /// Checks the pragmas of the module, and makes their versions.
    pub(super) fn specializations(
        &mut self,
        decls: &[&CstNode],
        instances: &[(usize, &CstNode)],
    ) -> R<()> {
        for (idx, ib) in instances {
            let Some(body) = ib.child_rule("BlockAfter") else {
                continue;
            };
            for td in body.child_rules("TopDecl") {
                if let Some(p) = td.child_rule("SpecPragma") {
                    self.specialize_in_instance(*idx, ib, p)
                        .map_err(|e| in_pragma(p, &e))?;
                }
            }
        }
        for p in decls.iter().filter_map(|td| td.child_rule("SpecPragma")) {
            self.specialize_function(p).map_err(|e| in_pragma(p, &e))?;
        }
        Ok(())
    }

    fn specialize_in_instance(&mut self, idx: usize, ib: &CstNode, p: &CstNode) -> R<()> {
        let Some(si) = p.child_rule("SpecInstance") else {
            // A version of one method, which is not made.
            let name = p.child_rule("VarName").map(name_of).unwrap_or_default();
            let mut methods = body_decls(ib).funs.into_iter();
            return if methods.any(|(m, _)| m == name) {
                Ok(())
            } else {
                Err(format!("the instance does not define '{name}'"))
            };
        };
        let inst = self.instance(idx).clone();
        let class_node = si.child_rule("QConId").ok_or("bad instance")?;
        let class = self.lookup_class(&text(class_node))?;
        if class != inst.class {
            return Err(format!(
                "the instance is of the class '{}'",
                class_display(&inst.class)
            ));
        }
        let counter = std::cell::Cell::new(0u32);
        let mut conv = TyConv {
            inf: self,
            depth: 0,
            marks: 0,
            wild: false,
            vars: BTreeMap::new(),
            allow_new: true,
            next: Box::new(|| {
                let v = counter.get();
                counter.set(v + 1);
                Ty::Gen(v)
            }),
        };
        let heads = si
            .child_rules("TypeAtom")
            .into_iter()
            .map(|a| conv.type_atom(a))
            .collect::<R<Vec<_>>>()?;
        let context = match si.child_rule("Context") {
            Some(c) => conv.context(c)?,
            None => Vec::new(),
        };
        drop(conv);
        if heads.len() != inst.heads.len() {
            return Err(format!(
                "the class '{}' has {} parameters",
                class_display(&class),
                inst.heads.len()
            ));
        }
        let (preds, equalities) = split_equalities(context);
        let to = Scheme {
            ngen: counter.get(),
            preds,
            equalities,
            ty: tuple(heads),
        };
        let of = Scheme {
            ngen: inst.ngen,
            preds: inst.context,
            equalities: inst.equalities,
            ty: tuple(inst.heads),
        };
        let dicts = self.dicts_at(p, &of, &to)?;
        let versions = self.new_versions.instances.entry(idx).or_default();
        add_version(versions, dicts);
        Ok(())
    }

    fn specialize_function(&mut self, p: &CstNode) -> R<()> {
        let name = p
            .child_rule("VarName")
            .map(name_of)
            .ok_or("'SPECIALIZE instance' is only allowed in an instance")?;
        let value = self.lookup_value(&name)?;
        let own = value.module == self.module;
        let by = p.child_rule("SpecBy").map(name_of);
        if by.is_some() != p.child_rule("SpecOpen").is_some_and(is_own) {
            return Err("only 'MIMOID_SPECIALIZE' names a function for the version".to_owned());
        }
        for te in p.child_rules("TypeExpr") {
            let to = self.sig_scheme(te)?;
            let dicts = self.dicts_at(p, &value.scheme, &to)?;
            if let Some(by) = &by {
                self.replace(&name, &value.kind, &dicts, &to, by)?;
            } else if own && let ValKind::Fn { sym, .. } = &value.kind {
                let versions = self.new_versions.functions.entry(sym.clone()).or_default();
                add_version(versions, dicts);
            }
        }
        Ok(())
    }

    /// Uses the function `by` in the version of `name` that has the dictionaries `dicts`.
    fn replace(
        &mut self,
        name: &str,
        kind: &ValKind,
        dicts: &[Dict],
        to: &Scheme,
        by: &str,
    ) -> R<()> {
        let unsigned = (self.module.clone(), by.to_owned());
        let function = match self.own_top.get(by) {
            Some(v) if v.scheme == *to && !self.own_unsigned.contains(&unsigned) => v.kind.clone(),
            _ => {
                return Err(format!(
                    "'{by}' is not a function of the module with the signature '{}'",
                    display_ty(&to.ty)
                ));
            }
        };
        let ValKind::Fn { sym: by_sym, arity } = function else {
            return Err(format!("'{by}' is not a function"));
        };
        let known: Vec<Option<Dict>> = dicts.iter().cloned().map(Some).collect();
        let is_known = !dicts.is_empty() && dicts.iter().all(|d| d.params().is_empty());
        let version = match kind {
            ValKind::Fn { sym, .. } if is_known => {
                let versions = self.new_versions.functions.entry(sym.clone()).or_default();
                add_version(versions, dicts.to_vec());
                versions.iter_mut().find(|v| v.dicts == known)
            }
            ValKind::Method { .. } if is_known && dicts.len() == 1 => match &dicts[0] {
                Dict::Inst { inst, args } => {
                    let args: Vec<Option<Dict>> = args.iter().cloned().map(Some).collect();
                    let versions = self.new_versions.instances.get_mut(inst);
                    versions.and_then(|vs| vs.iter_mut().find(|v| v.dicts == args))
                }
                _ => None,
            },
            _ => None,
        };
        let version = version.ok_or_else(|| format!("'{name}' has no version with this type"))?;
        version.by.insert(name.to_owned(), (by_sym, arity));
        Ok(())
    }

    /// The dictionaries of the constraints of `of` at the type `to`. The parameters in them are
    /// those of the constraints of `to`.
    fn dicts_at(&mut self, node: &CstNode, of: &Scheme, to: &Scheme) -> R<Vec<Dict>> {
        let outer = self.level;
        self.level += 1;
        let start = self.evidence.len();
        let rigid: Vec<Ty> = (0..to.ngen).map(|_| self.fresh_rigid()).collect();
        let at = |t: &Ty| t.map_gen(&|i| rigid[i as usize].clone());
        let givens: Vec<Given> = to
            .preds
            .iter()
            .enumerate()
            .map(|(i, p)| Given {
                pred: p.map(at),
                dict: Dict::Param(format!("_spec{i}")),
                last: false,
            })
            .collect();
        let equalities = map_equalities(&to.equalities, at);
        let ids = self.with_assumptions(&givens, &equalities, |s| {
            let (ty, preds) = s.instantiate(of);
            s.unify_at(&at(&to.ty), &ty, "a SPECIALIZE pragma")?;
            Ok(preds
                .into_iter()
                .map(|p| s.want(node, p))
                .collect::<Vec<_>>())
        });
        self.level = outer;
        let ids = ids?;
        let r = self.solve(outer, &[], &mut Vec::new(), false);
        self.note_failures(start, " (in a SPECIALIZE pragma)");
        self.first_failure(r)?;
        ids.into_iter().map(|id| self.finalize(id)).collect()
    }
}

fn is_own(open: &CstNode) -> bool {
    open.child_rule("SpecOwn").is_some()
}

fn in_pragma(p: &CstNode, e: &str) -> String {
    let here = at_place(place(p), "");
    if e.starts_with(&here) {
        e.to_owned()
    } else {
        here + e
    }
}

/// Adds the version with the dictionaries `dicts`, unless it knows none of them or is there.
fn add_version(versions: &mut Vec<Version>, dicts: Vec<Dict>) {
    let dicts: Vec<Option<Dict>> = dicts
        .into_iter()
        .map(|d| d.params().is_empty().then_some(d))
        .collect();
    let is_new = versions.iter().all(|v| v.dicts != dicts);
    if is_new && dicts.iter().any(Option::is_some) {
        versions.push(Version {
            dicts,
            by: BTreeMap::new(),
        });
    }
}
