//! The base classes, the type tests of classes and exceptions, and `System.IDisposable`
//! (ADR 0317).
//!
//! An instance of a class with a base is a pair of the instance of its base and the fields of its
//! own. So the methods of a class find its fields in an instance of each class that inherits it.

use super::exceptions::{self, INVALID_CAST, NULL_REFERENCE, exception_type, raise};
use super::only_child_rule;
use super::{
    Binding, LowerCtx, TAG_DERIVED, TAG_DISPOSABLE, TypeMemberInfo, TypedExpr, case_expr, error_at,
    unsupported_declaration, unsupported_expression, written_key,
};
use crate::typeck::{DICTIONARY, EXN, IDICTIONARY, two_arguments_of};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp as P};
use mimoid_lang_common::ast_kit::Pat;
use mimoid_lang_common::ir::{
    app, bool_lit, call_closure, if_else, int, let_in, make_con, p1, p2, rt_putstr, str_lit,
    throw_expr, try_catch, unit, unsupported as stop, var,
};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::{BTreeMap, BTreeSet};

/// The key of the implementation of `System.IDisposable` among the methods of a class. No member
/// has a name with a dot.
pub(super) const DISPOSE: &str = "System.IDisposable.Dispose";

/// What a type test does.
pub(super) enum Test {
    /// Every value of the static type passes.
    Always,
    /// The function tells whether a value passes.
    Call(String),
}

/// The fields of a class: its symbol, its tag, and their number.
#[derive(Clone)]
struct Class {
    sym: String,
    tag: u32,
    fields: usize,
    runtime_name: String,
    dispose: Option<String>,
}

/// The name of a class in the message of a cast, without the modules around it.
fn cast_name(runtime_name: &str) -> String {
    let name = runtime_name.rsplit('+').next();
    name.unwrap_or(runtime_name).to_owned()
}

fn class_of(
    sym: Option<&String>,
    tag: Option<u32>,
    fields: usize,
    runtime_name: &str,
    dispose: Option<&(String, usize, bool, bool)>,
) -> Option<Class> {
    Some(Class {
        sym: sym?.clone(),
        tag: tag?,
        fields,
        runtime_name: runtime_name.to_owned(),
        dispose: dispose.map(|(sym, ..)| sym.clone()),
    })
}

impl LowerCtx {
    /// The type definitions of this module and of the other modules, by symbol.
    fn classes(&self) -> Vec<Class> {
        let own = self.type_infos.values().map(TypeMemberInfo::to_export);
        let others = self.env.modules.values();
        let others = others.flat_map(|m| m.type_infos.values().cloned());
        let classes = own.chain(others).filter(|t| !t.runtime_name.is_empty());
        let classes = classes.filter_map(|t| {
            class_of(
                t.ctor_sym.as_ref(),
                t.ctor_tag,
                t.field_count,
                &t.runtime_name,
                t.methods.get(DISPOSE),
            )
        });
        let classes: BTreeMap<String, Class> = classes.map(|c| (c.sym.clone(), c)).collect();
        classes.into_values().collect()
    }

    /// Whether the class `info` has a base or a class with its name is one: then the type of an
    /// expression is not that of its value.
    pub(super) fn is_inherited(&self, info: &TypeMemberInfo) -> bool {
        let short = |name: &str| {
            let key = written_key(name);
            key.rsplit('.').next().unwrap_or(&key).to_owned()
        };
        let own = self.type_infos.values().map(|t| &t.base);
        let others = self.env.modules.values();
        let others = others.flat_map(|m| m.type_infos.values().map(|t| &t.base));
        let mut bases = own.chain(others).flatten();
        info.base.is_some() || bases.any(|b| short(b) == info.type_name)
    }

    /// Whether a class of the inputs has a base.
    fn has_bases(&self) -> bool {
        let mut own = self.type_infos.values().map(|t| &t.base);
        let others = self.env.modules.values();
        let mut others = others.flat_map(|m| m.type_infos.values().map(|t| &t.base));
        own.any(Option::is_some) || others.any(Option::is_some)
    }

    /// The base of the class `info`. The class of another module names it as that module sees it,
    /// so the name must stand for one class of the inputs.
    pub(super) fn base_of(&self, info: &TypeMemberInfo) -> Option<TypeMemberInfo> {
        let base = written_key(info.base.as_ref()?);
        let name = base.rsplit('.').next().unwrap_or(&base);
        let own = self.type_infos.values().cloned();
        let others = self.env.modules.values();
        let others = others.flat_map(|m| m.type_infos.values().map(TypeMemberInfo::from_export));
        let named = own.chain(others).filter(|t| t.type_name == name);
        let named = named.filter_map(|t| Some((t.ctor_sym.clone()?, t)));
        let mut named: Vec<_> = named.collect::<BTreeMap<_, _>>().into_values().collect();
        let base = named.pop();
        base.filter(|_| named.is_empty())
    }

    /// The class `name`, or the nearest of its bases that has the member `member`. It is the class
    /// `name` when none of them has it.
    pub(super) fn owner_of(&self, name: &str, member: &str) -> Option<TypeMemberInfo> {
        if let Some(info) = self.lookup_type_info(name) {
            let mut classes = std::iter::successors(Some(info.clone()), |i| self.base_of(i));
            if let Some(owner) = classes.find(|i| i.methods.contains_key(member)) {
                return Some(owner);
            }
            if name != DICTIONARY {
                return Some(info);
            }
        }
        (name == DICTIONARY)
            .then(|| self.owner_of(IDICTIONARY, member))
            .flatten()
    }

    fn class_alt(&self, class: &Class, body: FrontendExpr) -> FrontendAlt {
        let mut ctors = self.ctors.borrow_mut();
        ctors.register_fixed(class.sym.clone(), class.tag, class.fields);
        FrontendAlt {
            tag: class.tag,
            ctor_name: class.sym.clone(),
            bindings: (0..class.fields).map(|i| format!("_u{i}")).collect(),
            body,
        }
    }

    /// `x` by its class: `alts` for a class without a base, and otherwise first for the fields of
    /// its own and then, by the function `again`, for the instance `_base` of its base.
    fn by_class(
        &self,
        alts: Vec<FrontendAlt>,
        again: FrontendExpr,
        other: FrontendExpr,
    ) -> FrontendExpr {
        let derived = FrontendAlt {
            tag: TAG_DERIVED,
            ctor_name: "_Derived".to_owned(),
            bindings: vec!["_base".to_owned(), "_own".to_owned()],
            body: case_expr(var("_own"), alts.clone(), Some(again)),
        };
        let alts = alts.into_iter().chain([derived]).collect();
        case_expr(var("x"), alts, Some(other))
    }

    /// The part of the instance `this` of the class `info`, or of a class that inherits it, that
    /// holds the fields of `info`.
    pub(super) fn part_of_class(&mut self, info: &TypeMemberInfo, this: &str) -> FrontendExpr {
        let class = class_of(
            info.ctor_sym.as_ref(),
            info.ctor_tag,
            info.field_count,
            "",
            None,
        );
        let Some(class) = class.filter(|_| self.has_bases()) else {
            return var(this);
        };
        let name = self.runtime(&format!("part_{}", class.sym), |ctx, name| {
            let again = app(name, vec![var("_base")]);
            let whole = case_expr(
                var("x"),
                vec![
                    ctx.class_alt(&class, var("x")),
                    FrontendAlt {
                        tag: TAG_DERIVED,
                        ctor_name: "_Derived".to_owned(),
                        bindings: vec!["_base".to_owned(), "_own".to_owned()],
                        body: case_expr(
                            var("_own"),
                            vec![ctx.class_alt(&class, var("_own"))],
                            Some(again),
                        ),
                    },
                ],
                None,
            );
            ctx.define(name, &["x"], whole);
        });
        app(name, vec![var(this)])
    }

    pub(super) fn class_test(&mut self, info: &TypeMemberInfo) -> Option<String> {
        let class = class_of(
            info.ctor_sym.as_ref(),
            info.ctor_tag,
            info.field_count,
            "",
            None,
        )?;
        Some(self.runtime(&format!("is_{}", class.sym), |ctx, name| {
            let alt = ctx.class_alt(&class, bool_lit(true));
            let again = app(name, vec![var("_base")]);
            let body = ctx.by_class(vec![alt], again, bool_lit(false));
            let is_null = p1(P::ExactIsSmall, var("x"));
            ctx.define(name, &["x"], if_else(is_null, bool_lit(false), body));
        }))
    }

    /// The test `:? target` of a value of the type `ty`, or `None` when the program does not know
    /// the type of the value where it runs.
    pub(super) fn test_of(&mut self, ty: Option<&Ty>, target: &CstNode) -> Option<Test> {
        let text = target.collect_text();
        let path: Vec<String> = text.split('.').map(|p| p.trim().to_owned()).collect();
        if let Some(name) = self.exception_named(&path) {
            let is_exception = ty == Some(&Ty::con(EXN));
            return is_exception.then(|| {
                let test = self.exception_test(name);
                test.map_or(Test::Always, Test::Call)
            });
        }
        if ty.is_some() && self.type_at(target).as_ref() == ty {
            return Some(Test::Always);
        }
        if ty.is_some_and(|t| two_arguments_of(t, IDICTIONARY).is_some())
            && self.type_head(target).as_deref() == Some(DICTIONARY)
        {
            return Some(Test::Always);
        }
        // The value of a class has the tag of its class.
        let is_class = TypeMemberInfo::is_class;
        self.lookup_type_info(ty?.head_con()?).filter(is_class)?;
        let info = self.lookup_type_info(&written_key(&text))?;
        // Values do not keep the arguments of a generic class.
        let test = Some(info).filter(|i| is_class(i) && !text.contains('<'))?;
        self.class_test(&test).map(Test::Call)
    }

    /// The pattern `:? target` of a value of the type `ty`.
    pub(super) fn test_pattern(&mut self, ty: Option<&Ty>, target: &CstNode) -> Option<Pat> {
        Some(match self.test_of(ty, target)? {
            Test::Always => Pat::Wild,
            Test::Call(function) => Pat::Test(function, Box::new(Pat::Wild)),
        })
    }

    /// `x :?> target` for a test that the function `test` makes. `is_exception` tells whether the
    /// value is an exception, and otherwise it is an instance of a class.
    pub(super) fn tested_cast(
        &mut self,
        x: FrontendExpr,
        test: String,
        is_exception: bool,
        target: &CstNode,
    ) -> FrontendExpr {
        let text = target.collect_text();
        let path: Vec<String> = text.split('.').map(|p| p.trim().to_owned()).collect();
        let info = self.lookup_type_info(&written_key(&text));
        let wanted = match exception_type(&path) {
            Some(name) if is_exception => name.to_owned(),
            _ => info.map_or_else(|| text.trim().to_owned(), |i| cast_name(&i.runtime_name)),
        };
        let value = self.fresh.fresh("_cast");
        let name = if is_exception {
            exceptions::type_name(var(&value))
        } else {
            app(self.class_name(), vec![var(&value)])
        };
        let append = |x, y| p2(P::Append, x, y);
        let message = append(str_lit("Unable to cast object of type '"), name);
        let message = append(message, str_lit(format!("' to type '{wanted}'.")));
        let failure = raise(INVALID_CAST, message);
        let failure = if is_exception {
            failure
        } else {
            let null = raise(
                NULL_REFERENCE,
                str_lit("Object reference not set to an instance of an object."),
            );
            if_else(p1(P::ExactIsSmall, var(&value)), null, failure)
        };
        let is_it = app(test, vec![var(&value)]);
        let_in(value.clone(), x, if_else(is_it, var(&value), failure))
    }

    /// The function that gives the name of the class of a value.
    pub(super) fn class_name(&mut self) -> String {
        self.runtime("class_name", |ctx, name| {
            let classes = ctx.classes();
            let alts = |ctx: &Self| -> Vec<FrontendAlt> {
                let names = classes.iter();
                names
                    .map(|c| ctx.class_alt(c, str_lit(cast_name(&c.runtime_name))))
                    .collect()
            };
            let body = ctx.by_class(alts(ctx), str_lit(""), str_lit(""));
            ctx.define(name, &["x"], body);
        })
    }

    /// The type that the name `written` stands for through the abbreviations of this file. It is
    /// `written` when it has type arguments or names a class or an interface.
    pub(super) fn unabbreviated(&self, written: &str) -> String {
        let is_type = |name: &str| {
            let info = self.lookup_type_info(name);
            info.is_some_and(|i| i.is_class() || i.is_interface)
        };
        let next = |name: &String| {
            let target = self.type_abbrevs.get(name).filter(|_| !is_type(name))?;
            Some(target.join("."))
        };
        // An abbreviation that reaches itself is an error of F#.
        std::iter::successors(Some(written.trim().to_owned()), next)
            .take(self.type_abbrevs.len() + 1)
            .last()
            .unwrap_or_default()
    }

    /// Whether `name` is `System.Attribute`, and not a type of the inputs.
    fn is_attribute(&self, name: &str) -> bool {
        matches!(name, "Attribute" | "System.Attribute") && self.lookup_type_info(name).is_none()
    }

    /// `new Base(...)` of the clause `inherit` of a class.
    pub(super) fn lower_inherit(
        &mut self,
        clause: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let unsupported = || error_at(clause, "unsupported member of a type: a base class");
        let base = clause.child_rule("Type").ok_or_else(unsupported)?;
        let name = self.unabbreviated(&base.collect_text());
        let name = name.split('<').next().unwrap_or_default().trim();
        let path: Vec<String> = name.split('.').map(|p| p.trim().to_owned()).collect();
        let arg = clause.child_rule("Atomic").ok_or_else(unsupported)?;
        if clause.has_token("as") || clause.has_token("with") {
            return Err(unsupported());
        }
        let Some(constructor) = self
            .resolve_name(&path)
            .filter(|r| self.is_class_constructor(r.symbol()))
        else {
            if self.is_attribute(name) && arg.collect_text().trim() == "()" {
                return Ok(unit());
            }
            return Err(unsupported());
        };
        let args = if arg.collect_text().trim() == "()" {
            vec![TypedExpr::scalar(unit())]
        } else {
            vec![self.lower_atomic(arg, env, scope)?]
        };
        Ok(self.apply_resolved(constructor, args).expr)
    }

    /// The rest `body` of the constructor of a class after the instance `base` of its base.
    pub(super) fn after_base(
        &mut self,
        inherit: Option<&CstNode>,
        base: Option<String>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        body: FrontendExpr,
    ) -> Result<FrontendExpr, String> {
        match (inherit, base) {
            (Some(clause), Some(base)) => {
                Ok(let_in(base, self.lower_inherit(clause, env, scope)?, body))
            }
            _ => Ok(body),
        }
    }

    /// Whether `name` is `System.IDisposable`, and not a type of the inputs.
    pub(super) fn is_disposable(&self, name: &str) -> bool {
        let name: String = name.split_whitespace().collect();
        matches!(name.as_str(), "System.IDisposable" | "IDisposable")
            && self.lookup_type_info(&name).is_none()
    }

    /// `{ new System.IDisposable with ... }` has a constructor of its own.
    pub(super) fn disposable_info() -> TypeMemberInfo {
        TypeMemberInfo {
            type_name: "System.IDisposable".to_owned(),
            vtable_sym: Some("_Disposable".to_owned()),
            vtable_tag: Some(TAG_DISPOSABLE),
            vtable_slots: vec!["Dispose".to_owned()],
            is_interface: true,
            ..TypeMemberInfo::default()
        }
    }

    /// The function that disposes of a value, which its class chooses. A value that is `null` has
    /// nothing to dispose of. The program stops at `place` for a value that has no `Dispose`.
    fn dispose_function(&mut self) -> String {
        self.runtime("dispose", |ctx, name| {
            let alt = |tag, ctor: &str, binding: &str, body| FrontendAlt {
                tag,
                ctor_name: ctor.to_owned(),
                bindings: vec![binding.to_owned()],
                body,
            };
            let object = call_closure(var("_dispose"), vec![unit()]);
            let object = alt(TAG_DISPOSABLE, "_Disposable", "_dispose", object);
            let classes = ctx.classes().into_iter().filter_map(|c| {
                let dispose = c.dispose.clone()?;
                let body = app(dispose, vec![var("whole"), unit()]);
                Some(ctx.class_alt(&c, body))
            });
            let alts = [object].into_iter().chain(classes).collect();
            let again = app(name, vec![var("_base"), var("whole"), var("place")]);
            let mut other = || {
                let why = stop(&mut ctx.fresh, "cannot dispose of this value");
                let_in("_place", rt_putstr(var("place")), why)
            };
            let (small, boxed) = (other(), other());
            let body = ctx.by_class(alts, again, boxed);
            let small = if_else(p2(P::Eq, var("x"), int(0)), unit(), small);
            let body = if_else(p1(P::ExactIsSmall, var("x")), small, body);
            ctx.define(name, &["x", "whole", "place"], body);
        })
    }

    /// Dispose of the value `x`. `place` is where a program that cannot do so stops.
    pub(super) fn dispose(&mut self, x: &str, place: String) -> FrontendExpr {
        let name = self.dispose_function();
        app(name, vec![var(x), var(x), str_lit(place)])
    }

    /// `x.Dispose()` for a value of `System.IDisposable`
    pub(super) fn dispose_member(&mut self, node: &CstNode, x: FrontendExpr) -> FrontendExpr {
        let (value, param) = (self.fresh.fresh("_this_v"), self.fresh.fresh("__unit"));
        let place = self.place_text(node);
        let dispose = self.dispose(&value, place);
        let null = raise(
            NULL_REFERENCE,
            str_lit("Object reference not set to an instance of an object."),
        );
        let is_null = p2(P::Eq, var(&value), int(0));
        let is_small = p1(P::ExactIsSmall, var(&value));
        let is_null = if_else(is_small, is_null, bool_lit(false));
        let body = if_else(is_null, null, dispose);
        let clo = self.lift_closure(vec![param], body, &BTreeSet::from([value.clone()]));
        let_in(value, x, clo)
    }

    /// `node` as `file:line:column: `
    pub(super) fn place_text(&self, node: &CstNode) -> String {
        let start = node.span.start;
        format!("{}:{}:{}: ", self.file, start.line, start.column)
    }

    /// Run `last` after the value of `body` and before an exception of `body` goes on.
    pub(super) fn finally(
        &mut self,
        body: FrontendExpr,
        last: impl Fn() -> FrontendExpr,
    ) -> FrontendExpr {
        let [exn, result, done, failed] =
            ["_ex", "_result", "_done", "_failed"].map(|n| self.fresh.fresh(n));
        let handler = let_in(failed, last(), throw_expr(var(&exn)));
        let guarded = try_catch(body, exn.clone(), handler);
        let_in(&result, guarded, let_in(done, last(), var(&result)))
    }

    /// `use x = e` and the rest of its block, which `tail` lowers. `guard` makes the expression that
    /// computes the rest and then disposes of the value with its second argument.
    pub(super) fn lower_use(
        &mut self,
        la: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
        tail: impl FnOnce(
            &mut Self,
            &BTreeMap<String, Binding>,
            &BTreeSet<String>,
        ) -> Result<TypedExpr, String>,
        guard: impl FnOnce(
            &mut Self,
            FrontendExpr,
            FrontendExpr,
            &BTreeSet<String>,
        ) -> Result<FrontendExpr, String>,
    ) -> Result<TypedExpr, String> {
        let [binding] = la.child_rules("Binding")[..] else {
            return Err(unsupported_expression(la));
        };
        let unsupported = || unsupported_declaration(binding);
        let block = binding.child_rule("Block").ok_or_else(unsupported)?;
        let pattern = binding
            .child_rule("HeadPattern")
            .and_then(|p| only_child_rule(p, "Pattern"))
            .ok_or_else(unsupported)?;
        if binding.has_token("mutable") || super::is_fn_binding(binding) {
            return Err(unsupported());
        }
        let name = match self.lower_pattern(pattern)? {
            Pat::Var(name) => Some(name),
            Pat::Wild => None,
            _ => return Err(unsupported()),
        };
        let resource = self.lower_block(block, env, scope)?;
        let value = self.fresh.fresh("_resource");
        let mut env = env.clone();
        let mut scope = scope.clone();
        if let Some(name) = name {
            let type_name = resource.type_name.clone();
            let binding = Binding::val_typed(value.clone(), false, false, false, type_name);
            env.insert(name, binding);
        }
        scope.insert(value.clone());
        let mut body = tail(self, &env, &scope)?;
        let place = self.place_text(block);
        let dispose = self.dispose(&value, place);
        let guarded = guard(self, body.expr, dispose, &scope)?;
        body.expr = let_in(value, resource.expr, guarded);
        Ok(body)
    }

    /// An error for the base of a class, or for a member that would be virtual.
    pub(super) fn check_base(
        &self,
        clause: &CstNode,
        overrides: Option<&CstNode>,
    ) -> Result<(), String> {
        let name = clause.child_rule("Type").map(CstNode::collect_text);
        let name = self.unabbreviated(&name.unwrap_or_default());
        let name = name.split('<').next().unwrap_or_default().trim();
        // A base without arguments is that of a class that no expression makes. So is its base.
        let is_made = clause.child_rule("Atomic").is_some();
        let info = self.lookup_type_info(name);
        let is_class = info.is_some_and(|i| i.is_class() || (!is_made && !i.is_interface));
        if !is_class && !self.is_attribute(name) {
            return Err(error_at(
                clause,
                "unsupported member of a type: a base class",
            ));
        }
        let why = "unsupported member of a type: `override` in a class with a base";
        overrides.map_or(Ok(()), |node| Err(error_at(node, why)))
    }

    /// An instance of a class with a base.
    pub(super) fn derived(base: FrontendExpr, own: FrontendExpr) -> FrontendExpr {
        make_con(TAG_DERIVED, "_Derived", vec![base, own])
    }
}
