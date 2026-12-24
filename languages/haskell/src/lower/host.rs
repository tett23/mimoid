//! What a host gets and gives for a `ByteString` (ADR 0198): the bytes themselves, which are
//! one field of the value in Haskell. The wrappers of the public functions convert them.

use super::{alt, clean_hs_sym, ctor_ir, force, rename_func_refs_map, tuple_ctor};
use crate::infer::families::{family_result, head_and_args};
use crate::infer::{Program, qualify_fn_symbol};
use crate::types::{Scheme, Ty, tapp};
use mimoid::frontend_ir::{FrontendCoreModule, FrontendExpr as E, FrontendFunc, FrontendValType};
use mimoid_lang_common::ir::{
    app, call_closure, case_expr, closure, let_in, make_con, simple_fn, var,
};
use std::cell::Cell;
use std::collections::BTreeMap;

const BYTE_STRING: &str = "Data.ByteString.Internal.ByteString";

/// More type families than this in one type stay as they are.
const MAX_FAMILY_STEPS: usize = 1000;

/// The type of `scheme`, with what its equalities say about its variables and with the results
/// of its type families: `a ~ ByteString => a -> Elem T` may convert at both places.
pub(super) fn known_type(prog: &Program, scheme: &Scheme) -> Ty {
    let steps = Cell::new(MAX_FAMILY_STEPS);
    let mut ty = reduced(prog, &scheme.ty, &steps);
    for _ in &scheme.equalities {
        for (a, b) in &scheme.equalities {
            let (g, t) = match (a, b) {
                (Ty::Gen(g), t) | (t, Ty::Gen(g)) if t.head_con().is_some() => (*g, t),
                _ => continue,
            };
            ty = ty.map_gen(&|v| if v == g { t.clone() } else { Ty::Gen(v) });
        }
        ty = reduced(prog, &ty, &steps);
    }
    ty
}

fn reduced(prog: &Program, ty: &Ty, steps: &Cell<usize>) -> Ty {
    let ty = match ty {
        Ty::App(f, a) => tapp(reduced(prog, f, steps), reduced(prog, a, steps)),
        Ty::Forall(q) => q.map(&|t| reduced(prog, t, steps)),
        t => t.clone(),
    };
    let result = head_and_args(&ty).and_then(|(family, args)| {
        let args: Vec<Ty> = args.into_iter().cloned().collect();
        family_result(prog.family_instances.get(family)?, &args)
    });
    match result {
        Some(t) if steps.get() > 0 => {
            steps.set(steps.get() - 1);
            reduced(prog, &t, steps)
        }
        _ => ty,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum To {
    Host,
    Haskell,
}

impl To {
    fn back(self) -> To {
        match self {
            To::Host => To::Haskell,
            To::Haskell => To::Host,
        }
    }
}

/// A type with a place where a `ByteString` is converted.
enum Shape<'a> {
    Bytes,
    /// The constructors, each with its tag, name and field types.
    Data(Vec<(u32, String, Vec<&'a Ty>)>),
    Fun(&'a Ty, &'a Ty),
    Io(&'a Ty),
    /// A function of this number of dictionaries.
    Dicts(usize, &'a Ty),
}

fn shape(ty: &Ty) -> Option<Shape<'_>> {
    if let Ty::Forall(q) = ty {
        let inner = shape(&q.ty)?;
        return Some(match q.preds.len() {
            0 => inner,
            n => Shape::Dicts(n, &q.ty),
        });
    }
    let (Ty::Con(head), args) = ty.spine() else {
        return None;
    };
    let any = |ts: &[&Ty]| ts.iter().any(|t| shape(t).is_some());
    let con = |name: &str, fields: Vec<_>| {
        let (tag, ir) = ctor_ir("Prelude", name);
        (tag, ir, fields)
    };
    match (head.as_str(), args.as_slice()) {
        (BYTE_STRING, []) => Some(Shape::Bytes),
        _ if !any(&args) => None,
        ("->" | "Prelude.->", [a, b]) => Some(Shape::Fun(a, b)),
        ("IO" | "Prelude.IO", [a]) => Some(Shape::Io(a)),
        ("Prelude.Maybe", [a]) => Some(Shape::Data(vec![
            con("Nothing", Vec::new()),
            con("Just", vec![a]),
        ])),
        ("Prelude.Either", [a, b]) => Some(Shape::Data(vec![
            con("Left", vec![a]),
            con("Right", vec![b]),
        ])),
        (tuple, _) if is_tuple(tuple) => {
            let (tag, name) = tuple_ctor(args.len());
            Some(Shape::Data(vec![(tag, name, args)]))
        }
        _ => None,
    }
}

fn is_tuple(con: &str) -> bool {
    con.starts_with('(') && con.ends_with(')') && con.contains(',')
}

pub(super) fn is_byte_string(ty: &Ty) -> bool {
    matches!(ty, Ty::Con(c) if c == BYTE_STRING)
}

/// The functions of the base library that convert to the bytes of a host, and back.
pub(super) fn conversion_syms() -> [String; 2] {
    let module = clean_hs_sym("Data.ByteString.Internal");
    ["toHostBytes", "fromHostBytes"].map(|f| qualify_fn_symbol(&module, f))
}

/// The conversions of the wrappers, and the functions that the converted closures run.
pub(super) struct HostConversions {
    /// Off when the caller is a frontend, which reads the values of Haskell as they are.
    on: bool,
    to_host: String,
    to_haskell: String,
    funcs: Vec<FrontendFunc>,
    fresh: usize,
}

impl HostConversions {
    pub(super) fn new(core: &FrontendCoreModule, host: bool) -> Self {
        let [to_host, to_haskell] = conversion_syms();
        HostConversions {
            on: host && core.funcs.iter().any(|f| f.name == to_host),
            to_host,
            to_haskell,
            funcs: Vec::new(),
            fresh: 0,
        }
    }

    /// The type that the manifest gives a parameter of type `ty`.
    pub(super) fn param_type(&self, ty: &Ty) -> FrontendValType {
        if self.on && is_byte_string(ty) {
            FrontendValType::Bytes
        } else {
            FrontendValType::Unknown
        }
    }

    /// The parameters of a wrapper as Haskell values: their names, and the bindings of those
    /// that are converted. The types are those of the last parameters.
    pub(super) fn params(&mut self, params: &[String], tys: &[&Ty]) -> (Vec<String>, Vec<Bind>) {
        let dicts = params.len().saturating_sub(tys.len());
        let mut names = params.to_vec();
        let mut binds = Vec::new();
        for (name, ty) in names[dicts..].iter_mut().zip(tys) {
            if let Some(value) = self.convert(ty, var(&*name), To::Haskell) {
                *name = self.name("_hs_h");
                binds.push((name.clone(), value));
            }
        }
        (names, binds)
    }

    /// The result of a wrapper as a host reads it, or `None` when nothing in it is converted.
    pub(super) fn result(&mut self, value: E, ty: &Ty) -> Option<E> {
        let evaluated = matches!(ty.spine().0, Ty::Con(c) if is_tuple(c));
        self.convert_fields(ty, value, To::Host, evaluated)
    }

    /// The functions made so far, and the wrappers, call the converting functions under the
    /// names that `renames` gives them.
    pub(super) fn finish(
        self,
        wrappers: &mut Vec<FrontendFunc>,
        renames: &BTreeMap<String, String>,
    ) {
        wrappers.extend(self.funcs);
        let renames: BTreeMap<String, String> = [&self.to_host, &self.to_haskell]
            .into_iter()
            .filter_map(|f| renames.get(f).map(|new| (f.clone(), new.clone())))
            .collect();
        if !renames.is_empty() {
            for f in wrappers {
                rename_func_refs_map(&mut f.body, &renames);
            }
        }
    }

    fn name(&mut self, prefix: &str) -> String {
        self.fresh += 1;
        format!("{prefix}{}", self.fresh)
    }

    fn convert(&mut self, ty: &Ty, value: E, to: To) -> Option<E> {
        self.convert_fields(ty, value, to, false)
    }

    /// `value` converted, evaluated up to every `ByteString` in it. `evaluated` also evaluates
    /// the fields that stay as they are.
    fn convert_fields(&mut self, ty: &Ty, value: E, to: To, evaluated: bool) -> Option<E> {
        if !self.on {
            return None;
        }
        Some(match shape(ty)? {
            Shape::Dicts(n, ty) => self.after_dicts(n, ty, value, to)?,
            Shape::Bytes => {
                let f = match to {
                    To::Host => &self.to_host,
                    To::Haskell => &self.to_haskell,
                };
                app(f.clone(), vec![force(value)])
            }
            Shape::Data(ctors) => {
                let alts = ctors
                    .into_iter()
                    .map(|(tag, name, tys)| {
                        let fields: Vec<String> = tys.iter().map(|_| self.name("_hs_f")).collect();
                        let mut binds = Vec::new();
                        let mut built = Vec::new();
                        for (f, ty) in fields.iter().zip(tys) {
                            let new = match self.convert(ty, var(f), to) {
                                Some(e) => e,
                                None if evaluated => force(var(f)),
                                None => {
                                    built.push(var(f));
                                    continue;
                                }
                            };
                            let v = self.name("_hs_c");
                            built.push(var(&v));
                            binds.push((v, new));
                        }
                        alt(
                            tag,
                            &name,
                            fields,
                            bind_all(binds, make_con(tag, name.clone(), built)),
                        )
                    })
                    .collect();
                case_expr(force(value), alts, None)
            }
            Shape::Fun(a, b) => {
                let x = self.convert(a, var("x"), to.back()).unwrap_or(var("x"));
                let call = call_closure(force(var("f")), vec![var("a")]);
                let body = self.convert(b, call.clone(), to).unwrap_or(call);
                self.wrap_closure(value, let_in("a", x, body))
            }
            Shape::Io(a) => {
                let run = call_closure(force(var("f")), vec![var("x")]);
                let body = self.convert(a, run, to)?;
                self.wrap_closure(value, body)
            }
        })
    }

    fn after_dicts(&mut self, n: usize, ty: &Ty, value: E, to: To) -> Option<E> {
        if n == 0 {
            return self.convert(ty, value, to);
        }
        let given = call_closure(force(var("f")), vec![var("x")]);
        let body = self.after_dicts(n - 1, ty, given, to)?;
        Some(self.wrap_closure(value, body))
    }

    /// A closure that runs `body` on the closure `f`, which is `value`, and its argument `x`.
    fn wrap_closure(&mut self, value: E, body: E) -> E {
        let func = self.name("_hs_host_fn");
        let params = vec!["f".to_owned(), "x".to_owned()];
        self.funcs
            .push(simple_fn(func.clone(), false, params, body));
        let v = self.name("_hs_v");
        let_in(v.clone(), force(value), closure(func, vec![var(&v)]))
    }
}

pub(super) type Bind = (String, E);

pub(super) fn bind_all(binds: Vec<Bind>, body: E) -> E {
    binds
        .into_iter()
        .rev()
        .fold(body, |body, (name, value)| let_in(name, value, body))
}
