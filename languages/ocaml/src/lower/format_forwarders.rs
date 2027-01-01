//! Statically specialize private `Format.ksprintf` forwarders (ADR 0375).

use super::*;

const KSPRINTF: &str = "Format.ksprintf";

/// Record explicit .mli exports for this specialization. Signature includes can add
/// exports indirectly, so a file with an include is not eligible for specialization.
pub(super) fn note_interface(
    path: &Path,
    home: &ModulePath,
    cst: &CstNode,
    entries: &mut [ModuleEntry],
) {
    if path.extension().is_none_or(|ext| ext != "mli")
        || !cst.find_all("IncludeStmt").is_empty()
        || cst.find_all("SignatureItem").iter().any(|item| {
            item.collect_tokens()
                .first()
                .is_some_and(|(_, text)| *text == "include")
        })
        || !cst.find_all("ItemExtension").is_empty()
    {
        return;
    }
    let Some(entry) = entries.iter_mut().find(|entry| &entry.path == home) else {
        return;
    };
    entry.interface_values = Some(
        cst.find_all("ValueDescription")
            .into_iter()
            .chain(cst.find_all("PrimitiveDecl"))
            .filter_map(|decl| decl.child_rule("ValIdent"))
            .map(clean_val_ident)
            .collect(),
    );
}

#[derive(Clone)]
pub(super) struct Forwarder {
    continuation: TypedExpr,
    format_pos: Pos,
    variants: BTreeMap<String, String>,
}

pub(super) fn dynamic_format(pos: Pos, name: &str) -> String {
    format!(
        "{}:{}: unsupported dynamic format string in `{name}`",
        pos.line, pos.column
    )
}

impl LowerCtx {
    /// Lower the continuation under the definition's bindings. Only the writing of the
    /// format and the application result depend on the caller.
    pub(super) fn note_format_forwarder(
        &mut self,
        name: &str,
        sym: &str,
        binding: &CstNode,
    ) -> Result<bool, String> {
        let private = self
            .env
            .modules
            .get(&self.module_path)
            .and_then(|module| module.interface_values.as_ref())
            .is_some_and(|public| !public.contains(name));
        if !private {
            return Ok(false);
        }
        let Some((callee, continuation, format, param)) = forwarder_parts(binding) else {
            return Ok(false);
        };
        let Some(path) = exact_path(callee) else {
            return Ok(false);
        };
        if path.as_slice() != ["Format", "ksprintf"] || self.resolve_value(&path).is_some() {
            return Ok(false);
        }

        // A fresh variable makes references to the format parameter distinguishable from
        // inner bindings of the same spelling, including in lifted closures.
        let marker = self.fresh.fresh("_forward_format");
        let env = BTreeMap::from([(
            param,
            Binding::Val {
                var: marker.clone(),
                is_float: false,
            },
        )]);
        let scope = BTreeSet::from([marker.clone()]);
        let saved_mod_vars = self.local_mod_vars.clone();
        let saved_packages = self.local_packages.clone();
        let lowered = self.lower_simple_expr(continuation, &env, &scope);
        self.local_mod_vars = saved_mod_vars;
        self.local_packages = saved_packages;
        let lowered = lowered?;
        let mut free = BTreeSet::new();
        collect_free_vars(&lowered.expr, &BTreeSet::new(), &mut free);
        if free.contains(&marker) {
            return Err(dynamic_format(format.span.start, KSPRINTF));
        }
        self.format_forwarders.insert(
            sym.to_owned(),
            Forwarder {
                continuation: lowered,
                format_pos: format.span.start,
                variants: BTreeMap::new(),
            },
        );
        Ok(true)
    }

    pub(super) fn reject_format_forwarder_value(&self, symbol: &str) -> Result<(), String> {
        match self.format_forwarders.get(symbol) {
            Some(forwarder) => Err(dynamic_format(forwarder.format_pos, KSPRINTF)),
            None => Ok(()),
        }
    }

    pub(super) fn lower_format_forwarder_call(
        &mut self,
        symbol: &str,
        args: Vec<TypedExpr>,
    ) -> Result<TypedExpr, String> {
        let forwarder = &self.format_forwarders[symbol];
        let Some((format, rest)) = args.split_first() else {
            return Err(dynamic_format(forwarder.format_pos, KSPRINTF));
        };
        let format = self
            .resolve_static_format(&format.expr)
            .ok_or_else(|| dynamic_format(forwarder.format_pos, KSPRINTF))?;
        let variant = match forwarder.variants.get(&format) {
            Some(variant) => variant.clone(),
            None => {
                let format_args = [
                    forwarder.continuation.clone(),
                    TypedExpr::scalar(str_lit(&format)),
                ];
                let body = self.lower_known_format(
                    KSPRINTF,
                    &format_args,
                    1,
                    forwarder.format_pos,
                    &format,
                )?;
                let variant = self.fresh.fresh("format_forwarder");
                self.funcs
                    .push(simple_fn(&variant, false, Vec::new(), body.expr));
                self.format_forwarders
                    .get_mut(symbol)
                    .expect("forwarder remains in scope")
                    .variants
                    .insert(format, variant.clone());
                variant
            }
        };
        let call = app(variant, Vec::new());
        if rest.is_empty() {
            return Ok(TypedExpr::scalar(call));
        }
        // OCaml computes application operands right to left, before entering the forwarder.
        let bindings: Vec<_> = rest
            .iter()
            .map(|arg| (self.fresh.fresh("_forward_arg"), &arg.expr))
            .collect();
        let apply = call_closure(call, bindings.iter().map(|(name, _)| var(name)).collect());
        let expr = bindings
            .into_iter()
            .fold(apply, |body, (name, expr)| let_in(name, expr.clone(), body));
        Ok(TypedExpr::scalar(expr))
    }
}

fn exact_path(expr: &CstNode) -> Option<Vec<String>> {
    let dot = only_rule(expr).filter(|node| node.kind == "SimpleDot")?;
    let atom = only_rule(dot).filter(|node| node.kind == "SimpleAtom")?;
    let path = only_rule(atom).filter(|node| node.kind == "ValLongident")?;
    Some(val_longident_path(path))
}

fn forwarder_parts(binding: &CstNode) -> Option<(&CstNode, &CstNode, &CstNode, String)> {
    let params = binding.child_rule("FunParams")?;
    let pattern = only_rule(only_rule(params)?).filter(|node| node.kind == "SimpleParamPattern")?;
    let param = param_name(pattern);
    if pattern.collect_text().trim() != param || param == "_" {
        return None;
    }
    let body = binding.child_rule("FunBody")?.child_rule("SeqExpr")?;
    let call = std::iter::successors(Some(body), |node| only_rule(node))
        .find(|node| node.kind == "AppCore")?;
    let [continuation, format]: [&CstNode; 2] = call.child_rules("LabeledArg").try_into().ok()?;
    let continuation = only_rule(continuation).filter(|node| node.kind == "SimpleExpr")?;
    let format = only_rule(format).filter(|node| node.kind == "SimpleExpr")?;
    if exact_path(format)?.as_slice() != [param.as_str()] {
        return None;
    }
    Some((call.child_rule("SimpleExpr")?, continuation, format, param))
}
