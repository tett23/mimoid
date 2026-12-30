//! Packages of functions described by a named signature (ADR 0380).

use super::*;

#[derive(Clone)]
pub(super) struct Slot {
    name: String,
    pub(super) ty: LabelType,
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
        let slots = signature.and_then(|signature| {
            signature
                .child_rules("SignatureElement")
                .iter()
                .filter(|elt| elt.child_rule("SemiSemi").is_none())
                .map(|elt| {
                    let val = elt
                        .child_rule("SignatureItem")?
                        .child_rule("ValueDescription")?;
                    let name = clean_val_ident(val.child_rule("ValIdent")?);
                    let ty = self.type_at(val.child_rule("PossiblyPolyType")?, &BTreeMap::new());
                    matches!(&ty, LabelType::Fn(..)).then_some(Slot { name, ty })
                })
                .collect::<Option<Vec<_>>>()
        });
        // Remember unsupported definitions too, so they shadow an outer signature.
        self.package_signatures.insert(
            (
                self.module_path.clone(),
                name.collect_text().trim().to_owned(),
            ),
            slots,
        );
    }

    fn package_slots(&self, annotation: Option<&CstNode>) -> Option<&[Slot]> {
        let name = annotation?
            .child_rule("ModuleTypeWith")?
            .child_rule("MtyLongident")?
            .collect_text();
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
        modules
            .iter()
            .find_map(|module| self.package_signatures.get(&(module.clone(), name.clone())))?
            .as_deref()
    }

    pub(super) fn lower_pack(
        &mut self,
        atom: &CstNode,
        module: &CstNode,
    ) -> Result<TypedExpr, String> {
        let Some(path) = plain_module_path(module) else {
            if struct_of(module).is_some() {
                // Preserve the type-identifier representation used by the standard library.
                return Ok(TypedExpr::scalar(prim(PrimOp::RefNew, vec![int(0)])));
            }
            return Err(unsupported_declaration(atom));
        };
        let slots = self
            .package_slots(atom.child_rule("ModuleType"))
            .ok_or_else(|| unsupported_declaration(atom))?
            .to_vec();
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
                Ok(if arity == 0 {
                    app(symbol, Vec::new())
                } else {
                    self.eta_closure(&symbol, Vec::new(), arity)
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
            .package_slots(unpack.child_rule("ModuleType"))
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
