//! Packages of functions described by a named signature (ADR 0380).

use super::*;

#[derive(Clone)]
pub(super) struct Slot {
    name: String,
    pub(super) ty: LabelType,
}

#[derive(Clone)]
pub(super) struct PackageSig {
    slots: Vec<Slot>,
    has_type_decls: bool,
}

#[derive(Clone)]
pub(super) struct Package {
    binding: String,
    slots: Vec<Slot>,
}

impl LowerCtx {
    pub(super) fn note_package_signature(&mut self, decl: &CstNode) {
        let Some(name) = decl.child_rule("Ident") else {
            return;
        };
        let signature = decl
            .child_rule("ModuleType")
            .and_then(|ty| ty.child_rule("ModuleTypeWith"))
            .and_then(|ty| ty.child_rule("Signature"));
        let sig = signature.and_then(|signature| {
            let mut slots = Vec::new();
            let mut has_type_decls = false;
            for elt in signature.child_rules("SignatureElement") {
                if elt.child_rule("SemiSemi").is_some() {
                    continue;
                }
                let item = elt.child_rule("SignatureItem")?;
                if item.child_rule("TypeDecls").is_some()
                    || item.child_rule("TypeSubstDecls").is_some()
                {
                    has_type_decls = true;
                    continue;
                }
                let val = item.child_rule("ValueDescription")?;
                let name = clean_val_ident(val.child_rule("ValIdent")?);
                let ty = self.type_at(val.child_rule("PossiblyPolyType")?, &BTreeMap::new());
                if !matches!(&ty, LabelType::Fn(..)) {
                    return None;
                }
                slots.push(Slot { name, ty });
            }
            Some(PackageSig {
                slots,
                has_type_decls,
            })
        });
        // Remember unsupported definitions too, so they shadow an outer signature.
        self.package_signatures.insert(
            (
                self.module_path.clone(),
                name.collect_text().trim().to_owned(),
            ),
            sig,
        );
    }

    fn package_slots(
        &self,
        annotation: Option<&CstNode>,
        allow_type_decls: bool,
    ) -> Option<&[Slot]> {
        let (ident, has_with) = base_module_type(annotation?)?;
        let name = ident.collect_text();
        let path: Vec<String> = name.split('.').map(|part| part.trim().to_owned()).collect();
        let (name, qual) = path.split_last()?;
        let modules = if qual.is_empty() {
            self.module_path
                .ancestors()
                .chain(self.open_modules())
                .collect()
        } else {
            self.modules_named(qual)
        };
        let sig = modules
            .iter()
            .find_map(|module| self.package_signatures.get(&(module.clone(), name.clone())))?
            .as_ref()?;
        if sig.has_type_decls && !allow_type_decls && !has_with {
            return None;
        }
        Some(&sig.slots)
    }

    pub(super) fn note_pattern_package(&mut self, node: &CstNode, name: &str, binding: &str) {
        let Some((mod_name, annotation)) = module_pattern_annotation(node) else {
            return;
        };
        if mod_name != name {
            return;
        }
        if let Some(slots) = self.package_slots(annotation, true) {
            let slots = slots.to_vec();
            self.local_packages.insert(
                mod_name,
                Package {
                    binding: binding.to_owned(),
                    slots,
                },
            );
        } else {
            self.local_packages.remove(&mod_name);
        }
    }

    pub(super) fn note_bound_package(&mut self, node: &CstNode, p_env: &BTreeMap<String, String>) {
        let Some((mod_name, annotation)) = module_pattern_annotation(node) else {
            return;
        };
        let Some(binding) = p_env.get(&mod_name) else {
            return;
        };
        if let Some(slots) = self.package_slots(annotation, true) {
            let slots = slots.to_vec();
            self.local_packages.insert(
                mod_name,
                Package {
                    binding: binding.clone(),
                    slots,
                },
            );
        } else {
            self.local_packages.remove(&mod_name);
        }
    }

    pub(super) fn extract_param_packages(&self, sb: &CstNode) -> Option<Vec<Option<Vec<Slot>>>> {
        let fp = sb.child_rule("FunParams")?;
        let mut out = Vec::new();
        let mut any = false;
        for p in fp.child_rules("FunParam") {
            let Some(spp) = p.child_rule("SimpleParamPattern") else {
                continue;
            };
            let pat = spp
                .child_rule("Pattern")
                .or_else(|| spp.child_rule("SimplePattern"));
            let slots = pat
                .and_then(module_pattern_annotation)
                .and_then(|(_, annotation)| self.package_slots(annotation, false))
                .map(|slots| {
                    any = true;
                    slots.to_vec()
                });
            out.push(slots);
        }
        any.then_some(out)
    }

    pub(super) fn lower_pack(
        &mut self,
        atom: &CstNode,
        module: &CstNode,
    ) -> Result<TypedExpr, String> {
        self.lower_pack_with_slots(atom, module, None)
    }

    pub(super) fn lower_pack_with_slots(
        &mut self,
        atom: &CstNode,
        module: &CstNode,
        expected: Option<&[Slot]>,
    ) -> Result<TypedExpr, String> {
        let Some(path) = plain_module_path(module) else {
            if struct_of(module).is_some() {
                // Preserve the type-identifier representation used by the standard library.
                return Ok(TypedExpr::scalar(prim(PrimOp::RefNew, vec![int(0)])));
            }
            return Err(unsupported_declaration(atom));
        };
        let slots = if atom.child_rule("ModuleType").is_some() {
            self.package_slots(atom.child_rule("ModuleType"), false)
                .ok_or_else(|| unsupported_declaration(atom))?
                .to_vec()
        } else if let Some(expected) = expected {
            expected.to_vec()
        } else {
            return Err(unsupported_declaration(atom));
        };
        let values = slots
            .iter()
            .map(|slot| {
                let mut qualified = path.clone();
                qualified.push(slot.name.clone());
                if let Some(value) = self.package_value(&qualified) {
                    return Ok(value);
                }
                let (symbol, arity) = self
                    .resolve_value(&qualified)
                    .ok_or_else(|| unresolved_name(module))?;
                self.reject_format_forwarder_value(&symbol)?;
                self.check_extern(&symbol, module)?;
                let caps = self.sym_captures(&symbol);
                Ok(if arity == 0 {
                    app(symbol, caps.into_iter().map(var).collect())
                } else {
                    self.eta_closure(&symbol, caps, arity)
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let array = self.fresh.fresh("_package");
        let length = values.len() as i64;
        let body = values
            .into_iter()
            .enumerate()
            .rev()
            .fold(var(&array), |next, (i, value)| {
                let_in(
                    self.fresh.fresh("_slot"),
                    prim(PrimOp::ArraySet, vec![var(&array), int(i as i64), value]),
                    next,
                )
            });
        Ok(TypedExpr::scalar(let_in(
            array,
            prim(PrimOp::ArrayNew, vec![int(length), int(0)]),
            body,
        )))
    }

    pub(super) fn lower_unpack(
        &mut self,
        node: &CstNode,
        name: String,
        unpack: &CstNode,
        body: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let slots = self
            .package_slots(unpack.child_rule("ModuleType"), false)
            .ok_or_else(|| unsupported_declaration(node))?
            .to_vec();
        let value = unpack
            .child_rule("Expr")
            .ok_or_else(|| unsupported_declaration(node))?;
        let value = self.lower_expr(value, env, scope)?;
        let binding = self.fresh.fresh("_unpack");
        let mut inside = scope.clone();
        inside.insert(binding.clone());
        let previous = self.local_packages.insert(
            name.clone(),
            Package {
                binding: binding.clone(),
                slots,
            },
        );
        let result = self.lower_seq_expr(body, env, &inside);
        self.restore_local_package(name, previous);
        let body = result?;
        Ok(TypedExpr {
            expr: let_in(binding, value.expr, body.expr),
            is_float: body.is_float,
        })
    }

    pub(super) fn restore_local_package(&mut self, name: String, previous: Option<Package>) {
        if let Some(package) = previous {
            self.local_packages.insert(name, package);
        } else {
            self.local_packages.remove(&name);
        }
    }

    fn package_slot(&self, path: &[String]) -> Option<(&Package, usize)> {
        let [module, name] = path else {
            return None;
        };
        let package = self.local_packages.get(module)?;
        let slot = package.slots.iter().position(|slot| &slot.name == name)?;
        Some((package, slot))
    }

    pub(super) fn package_type(&self, path: &[String]) -> Option<LabelType> {
        let (package, slot) = self.package_slot(path)?;
        Some(package.slots[slot].ty.clone())
    }

    pub(super) fn package_value(&self, path: &[String]) -> Option<FrontendExpr> {
        let (package, slot) = self.package_slot(path)?;
        Some(prim(
            PrimOp::ArrayGet,
            vec![var(&package.binding), int(slot as i64)],
        ))
    }

    pub(super) fn is_package_path(&self, path: &[String]) -> bool {
        path.len() > 1 && self.local_packages.contains_key(&path[0])
    }
}

pub(super) fn unpack_expression(binding: &CstNode) -> Option<&CstNode> {
    let parens = binding
        .child_rule("ModuleExpr")?
        .child_rule("ModuleExprApp")?
        .child_rule("ParenModuleExpr")?;
    (parens.has_token("val")
        && parens.child_rule("ColonGt").is_none()
        && parens.child_rules("ModuleType").len() == 1)
        .then_some(parens)
}

pub(super) fn base_module_type(mut ty: &CstNode) -> Option<(&CstNode, bool)> {
    let mut has_with = false;
    loop {
        if let Some(inner) = ty.child_rule("ModuleType") {
            ty = inner;
        } else if let Some(with) = ty.child_rule("ModuleTypeWith") {
            has_with = has_with || with.has_token("with");
            ty = with;
        } else {
            return ty.child_rule("MtyLongident").map(|id| (id, has_with));
        }
    }
}

pub(super) fn unwrap_unannotated_pack(node: &CstNode) -> Option<(&CstNode, &CstNode)> {
    let mut cur = node;
    loop {
        if cur.kind == "SimpleAtom" {
            if cur.child_rule("ModuleType").is_some() {
                return None;
            }
            let module = cur.child_rule("ModuleExpr")?;
            return Some((cur, module));
        }
        cur = only_rule(cur)?;
    }
}

pub(super) fn module_pattern_annotation(node: &CstNode) -> Option<(String, Option<&CstNode>)> {
    let mut cur = node;
    while cur.kind != "SimplePattern" {
        cur = only_rule(cur)?;
    }
    if !cur.has_token("module") {
        return None;
    }
    let name = cur
        .child_rule("ModuleName")?
        .collect_text()
        .trim()
        .to_owned();
    Some((name, cur.child_rule("ModuleType")))
}
