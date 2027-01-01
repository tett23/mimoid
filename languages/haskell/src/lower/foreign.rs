//! Lowering of `foreign import` and `foreign export` (ADR 0184).

use mimoid::frontend_ir::FrontendHostEffect;

use super::*;
use crate::ffi::{
    CAbiClass, CAbiType, ForeignExport, ForeignImport, InModule, Marshal, export_binding,
    export_decls, import_decls, signature,
};

/// An import with what is needed to drop it when nothing calls it.
pub(super) struct LoweredImport {
    /// The function with the host call.
    func: String,
    is_lib: bool,
    capi: bool,
    item: InModule<ForeignImport>,
}

#[derive(Default)]
pub(super) struct Foreign {
    imports: Vec<LoweredImport>,
    exports: Vec<InModule<ForeignExport>>,
    export_funcs: Vec<FrontendFunc>,
    /// The Haskell functions that `export_funcs` call.
    export_bindings: BTreeSet<String>,
    /// See [`crate::ffi::HaskellFfi::first_decl`].
    first_decl: Option<String>,
}

fn abi_types(ms: &[Marshal]) -> Vec<CAbiType> {
    ms.iter().map(|m| m.c.clone()).collect()
}

const fn val_type(c: CAbiClass) -> FrontendValType {
    match c {
        CAbiClass::Float32 | CAbiClass::Float64 => FrontendValType::Float64,
        CAbiClass::Value => FrontendValType::Unknown,
        _ => FrontendValType::Scalar,
    }
}

impl Lw<'_> {
    pub(super) fn foreign_decls(&mut self) -> R<()> {
        for d in import_decls(self.root)? {
            let what = format!("foreign import {}", d.name);
            let sig = signature(self.prog, self.foreign_type(&d.name)?, &what, self.is_lib)?;
            self.note_decl(&what);
            let sym = self.top_sym(&d.name);
            let op = format!("mimoid_ffi_{sym}");
            let params: Vec<String> = (0..sig.params.len()).map(|i| format!("a{i}")).collect();
            let call = self.import_call(&op, &params, &sig.params, sig.result.as_ref())?;
            let func = if sig.io {
                let run = derived_symbol(&sym, "ffi");
                let mut ps = params.clone();
                ps.push("w".to_owned());
                self.push_fn(run.clone(), ps, call);
                let action = closure(run.clone(), params.iter().map(var).collect());
                self.push_fn(sym, params, action);
                run
            } else {
                self.push_fn(sym.clone(), params, call);
                sym
            };
            self.out.foreign.imports.push(LoweredImport {
                func,
                is_lib: self.is_lib,
                capi: d.capi,
                item: InModule {
                    module: self.msym.to_owned(),
                    item: ForeignImport {
                        op,
                        entity: d.entity,
                        params: abi_types(&sig.params),
                        result: sig.result.map(|m| m.c),
                    },
                },
            });
        }
        for d in export_decls(self.root)? {
            let defined = |e: &InModule<ForeignExport>| e.item.c_name == d.c_name;
            if self.out.foreign.exports.iter().any(defined) {
                return Err(format!("foreign export {} is defined twice", d.c_name));
            }
            let binding = export_binding(&d.c_name);
            let what = format!("foreign export {}", d.name);
            let sig = signature(self.prog, self.foreign_type(&binding)?, &what, self.is_lib)?;
            self.note_decl(&what);
            let core_symbol = format!("mimoid_ffi_export_{}", d.c_name);
            let func = self.export_func(&core_symbol, &binding, &sig)?;
            self.out.foreign.export_funcs.push(func);
            let binding = self.top_sym(&binding);
            self.out.foreign.export_bindings.insert(binding);
            self.out.foreign.exports.push(InModule {
                module: self.msym.to_owned(),
                item: ForeignExport {
                    c_name: d.c_name,
                    core_symbol,
                    params: abi_types(&sig.params),
                    result: sig.result.map(|m| m.c),
                },
            });
        }
        Ok(())
    }

    fn note_decl(&mut self, what: &str) {
        if !self.is_lib {
            self.out
                .foreign
                .first_decl
                .get_or_insert_with(|| what.to_owned());
        }
    }

    fn foreign_type(&self, name: &str) -> R<&Ty> {
        self.info
            .foreign
            .get(name)
            .ok_or_else(|| format!("internal: no type for foreign '{name}'"))
    }

    /// The function `name` of `GHC.Exts`, which has it when the program has `foreign`
    /// declarations.
    fn exts_fn(&self, name: &str) -> String {
        crate::infer::qualify_fn_symbol(&clean_hs_sym("GHC.Exts"), name)
    }

    /// The pointer array of an address in a `ByteString`, which has no pointers. Only a
    /// program with `foreign` declarations looks at it.
    pub(super) fn no_slots(&self) -> E {
        let exts = self.prog.ifaces.get("GHC.Exts");
        if exts.is_some_and(|i| i.values.contains_key("emptySlots#")) {
            app(self.exts_fn("emptySlots#"), Vec::new())
        } else {
            unit()
        }
    }

    /// Evaluates `value` and takes it out of its newtype constructors.
    fn unwrap_newtypes(&mut self, value: E, m: &Marshal) -> R<E> {
        let mut cur = force(value);
        for (module, name) in &m.newtypes {
            if let Some((tag, ir)) = self.ctor(module, name)?.heap() {
                let f = self.fresh("_nt");
                cur = case_expr(
                    cur,
                    vec![alt(tag, &ir, vec![f.clone()], force(var(f)))],
                    None,
                );
            }
        }
        Ok(cur)
    }

    fn wrap_newtypes(&mut self, raw: E, m: &Marshal) -> R<E> {
        m.newtypes.iter().rev().try_fold(raw, |e, (module, name)| {
            let c = self.ctor(module, name)?;
            Ok(self.build_con(&c, vec![e]))
        })
    }

    /// Passes `params` to the host effect `op`, and gives the result its Haskell form.
    fn import_call(
        &mut self,
        op: &str,
        params: &[String],
        types: &[Marshal],
        result: Option<&Marshal>,
    ) -> R<E> {
        let mut args = Vec::new();
        // What to put around the call, from the outside.
        let mut layers: Vec<Box<dyn FnOnce(E) -> E>> = Vec::new();
        for (p, m) in params.iter().zip(types) {
            // The value stays as it is, evaluated or not.
            if m.c.class == CAbiClass::Value {
                args.push(var(p));
                continue;
            }
            let v = self.fresh("_arg");
            let raw = self.unwrap_newtypes(var(p), m)?;
            let name = v.clone();
            layers.push(Box::new(move |body| let_strict(name, raw, body)));
            match m.c.class {
                CAbiClass::Pointer => {
                    let [bytes, slots, off, bs, o] =
                        ["_bytes", "_slots", "_off", "_bs", "_o"].map(|n| self.fresh(n));
                    let (tag, ir) = self
                        .ctor("GHC.Exts", "Addr#")?
                        .heap()
                        .ok_or("internal: Addr#")?;
                    args.extend([var(&bs), var(&o)]);
                    layers.push(Box::new(move |body| {
                        let body = let_strict(o, force(var(&off)), body);
                        let body = let_strict(bs, force(var(&bytes)), body);
                        case_expr(
                            var(v),
                            vec![alt(tag, &ir, vec![bytes, slots, off], body)],
                            None,
                        )
                    }));
                }
                CAbiClass::Bool => args.push(if_else(var(v), int(1), int(0))),
                _ => args.push(var(v)),
            }
        }
        let r = self.fresh("_res");
        let value = match result {
            None => unit(),
            Some(m) => {
                let raw = match m.c.class {
                    CAbiClass::Pointer => app(self.exts_fn("rawAddr#"), vec![var(&r)]),
                    CAbiClass::Bool => prim_w64(PrimOp::Ne, vec![var(&r), int(0)]),
                    _ => var(&r),
                };
                self.wrap_newtypes(raw, m)?
            }
        };
        let value = match result {
            Some(m) if m.c.class == CAbiClass::Value => value,
            _ => force(value),
        };
        let call = let_strict(r, host_call(None, op, args), value);
        Ok(layers.into_iter().rev().fold(call, |body, l| l(body)))
    }

    /// The function that C calls: it takes and returns 64-bit integers and floats, runs an
    /// `IO` result, and ends the program at an uncaught exception, which cannot go through the C caller.
    fn export_func(
        &mut self,
        core_symbol: &str,
        binding: &str,
        sig: &crate::ffi::Signature,
    ) -> R<FrontendFunc> {
        let params: Vec<String> = (0..sig.params.len()).map(|i| format!("a{i}")).collect();
        let mut args = Vec::new();
        for (p, m) in params.iter().zip(&sig.params) {
            let raw = match m.c.class {
                CAbiClass::Pointer => app(self.exts_fn("rawAddr#"), vec![var(p)]),
                CAbiClass::Bool => prim_w64(PrimOp::Ne, vec![var(p), int(0)]),
                _ => var(p),
            };
            args.push(self.wrap_newtypes(raw, m)?);
        }
        let f = app(self.top_sym(binding), Vec::new());
        let mut run = self.call_value(f, args);
        if sig.io {
            run = call_closure(force(run), vec![unit()]);
        }
        let v = self.fresh("_value");
        let body = match &sig.result {
            None => let_strict(v, force(run), int(0)),
            Some(m) => {
                let raw = self.unwrap_newtypes(run, m)?;
                let out = match m.c.class {
                    CAbiClass::Pointer => force(app(self.exts_fn("addrToInt#"), vec![var(&v)])),
                    CAbiClass::Bool => if_else(var(&v), int(1), int(0)),
                    _ => var(&v),
                };
                let_strict(v, raw, out)
            }
        };
        let stop = app(self.exts_fn("ffiUncaught#"), Vec::new());
        let stop = call_closure(force(stop), vec![unit()]);
        let body = try_catch(
            body,
            "_hs_uncaught",
            let_strict(self.fresh("_u"), stop, int(0)),
        );
        let mut func = simple_fn(core_symbol, true, params, body);
        func.param_types = sig.params.iter().map(|m| val_type(m.c.class)).collect();
        func.ret_type = sig
            .result
            .as_ref()
            .map_or(FrontendValType::Scalar, |m| val_type(m.c.class));
        Ok(func)
    }
}

fn host_effect(i: &ForeignImport) -> FrontendHostEffect {
    let params = i
        .params
        .iter()
        .flat_map(|p| match p.class {
            CAbiClass::Pointer => vec![FrontendValType::HeapPtr, FrontendValType::Scalar],
            c => vec![val_type(c)],
        })
        .collect();
    FrontendHostEffect {
        eff: None,
        op: i.op.clone(),
        params,
        ret: i
            .result
            .as_ref()
            .map_or(FrontendValType::Scalar, |r| val_type(r.class)),
        purity: Purity::MutOrHostEffect,
        import_module: Some("mimoid_ffi".to_owned()),
        import_name: Some(i.op.clone()),
        metered: false,
    }
}

/// Keeps the functions that the exported ones call as they are: a public one gets another
/// arity. Call this before the public functions of `core` get their wrappers.
pub(super) fn hide_export_bindings(core: &mut FrontendCoreModule, out: &Out) {
    for f in &mut core.funcs {
        if out.foreign.export_bindings.contains(&f.name) {
            f.is_pub = false;
        }
    }
}

/// Adds the exported functions to `core`. They are roots of the program.
pub(super) fn add_exports(core: &mut FrontendCoreModule, out: &mut Out) {
    let funcs = std::mem::take(&mut out.foreign.export_funcs);
    out.user_funcs.extend(funcs.iter().map(|f| f.name.clone()));
    core.funcs.extend(funcs);
}

impl Foreign {
    pub(super) fn is_empty(&self) -> bool {
        self.imports.is_empty() && self.exports.is_empty()
    }

    /// Declares the host effects of the imports. An import of the library that nothing calls
    /// gets no C.
    pub(super) fn finish(
        self,
        core: &mut FrontendCoreModule,
        reachable: &BTreeSet<String>,
    ) -> Option<crate::ffi::HaskellFfi> {
        let mut imports = Vec::new();
        for i in self.imports {
            if i.is_lib && !reachable.contains(&i.func) {
                // An exported function has its body in `__1inner`, under a wrapper.
                let inner = derived_symbol(&i.func, "inner");
                let same = |f: &&mut FrontendFunc| f.name == inner || f.name == i.func;
                for f in core.funcs.iter_mut().filter(same) {
                    f.body = unit();
                }
                continue;
            }
            core.host_effects.push(host_effect(&i.item.item));
            imports.push((i.item, i.capi));
        }
        if imports.is_empty() && self.exports.is_empty() {
            return None;
        }
        Some(crate::ffi::build_ffi(
            imports,
            self.exports,
            self.first_decl
                .unwrap_or_else(|| "foreign import".to_owned()),
        ))
    }
}
