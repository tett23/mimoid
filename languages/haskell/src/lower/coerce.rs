//! What `unsafeCoerce`, `unsafeCoerce#` and `coerce` do at each use (ADR 0253).

use super::*;
use crate::infer::{CtorInfo, display_ty, split_fun};
use crate::types::{Quantified, tapps};
use mimoid::builtins::REINTERPRET_BUILTIN;

/// How a value of one type becomes a value of another type.
#[derive(Clone, Debug, PartialEq)]
enum CoercePlan {
    /// The value itself.
    Same,
    /// `__reinterpret`: the types are only known when the program runs.
    Boundary,
    /// The low 64 bits of an `Integer` or a `Natural`.
    ExactToRaw,
    /// An `Int` as an `Integer`, or a `Word` as a `Natural`.
    RawToExact { natural: bool },
    /// The function that makes a dictionary of `class` from its argument, the only method.
    WithDict { class: String },
    /// The same fields under the constructor at the same place of another type.
    Retag { from: Ty, to: Ty },
}

const ANY: &str = "GHC.Exts.Any";
const NATURAL: &str = "Numeric.Natural.Natural";
const BYTE_ARRAYS: [&str; 2] = ["GHC.Exts.ByteArray#", "GHC.Exts.MutableByteArray#"];

fn is_coercion(o: &Occ) -> bool {
    matches!(
        (o.module.as_str(), o.name.as_str()),
        ("Unsafe.Coerce", "unsafeCoerce")
            | ("GHC.Exts", "unsafeCoerce#")
            | ("Data.Coerce", "coerce")
    )
}

/// `Int`, `Int64`, `Word` or `Word64`.
fn is_raw_64(t: &Ty) -> bool {
    matches!(t, Ty::Con(c) if c == "Prelude.Int"
        || FixedInt::from_type_name(c).is_some_and(|f| f.bits == 64))
}

fn is_exact(t: &Ty) -> bool {
    matches!(t, Ty::Con(c) if c == "Prelude.Integer" || c == NATURAL)
}

fn is_unit(t: &Ty) -> bool {
    matches!(t, Ty::Con(c) if c == "()")
}

/// A type that a declaration gives no constructor, because the compiler knows it. The parameter
/// at the index of the result is only a label.
fn label_parameter(name: &str) -> Option<usize> {
    let labelled = ["GHC.Prim.State#", BYTE_ARRAYS[1], "GHC.Exts.MutableArray#"];
    labelled.contains(&name).then_some(0)
}

/// The function that GHC has for a pair of types that are represented differently.
fn cast_hint(from: &Ty, to: &Ty) -> &'static str {
    let name = |t: &Ty| t.head_con().map(str::to_owned).unwrap_or_default();
    match (name(from).as_str(), name(to).as_str()) {
        ("Prelude.Double", "GHC.Word.Word64") => " (use GHC.Float.castDoubleToWord64)",
        ("GHC.Word.Word64", "Prelude.Double") => " (use GHC.Float.castWord64ToDouble)",
        ("Prelude.Float", "GHC.Word.Word32") => " (use GHC.Float.castFloatToWord32)",
        ("GHC.Word.Word32", "Prelude.Float") => " (use GHC.Float.castWord32ToFloat)",
        _ => "",
    }
}

/// Compares types by the values that they have.
struct Shapes<'a> {
    prog: &'a Program,
    /// The pairs that are being compared. A pair in a `newtype` that contains itself is equal if
    /// the rest is.
    pairs: Vec<(Ty, Ty)>,
}

/// A `newtype` that contains itself at ever larger types has no end.
const MAX_PAIRS: usize = 200;

impl Shapes<'_> {
    fn ctor_of(&self, name: &str) -> Option<&Arc<CtorInfo>> {
        self.prog.ctors.values().find(|c| c.type_name == name)
    }

    /// Nothing says which values `t` has: a type variable, `Any` or a type family.
    fn is_unknown(&self, t: &Ty) -> bool {
        match t.spine().0 {
            Ty::Con(c) => c == ANY || self.prog.families.contains_key(c),
            Ty::Forall(_) | Ty::App(..) => false,
            Ty::Var(_) | Ty::Gen(_) | Ty::Bound(..) => true,
        }
    }

    /// The type that a `newtype` or a `forall` without constraints has inside. GHC has a data
    /// type for `Natural`.
    fn open(&self, t: &Ty) -> Option<Ty> {
        if let Ty::Forall(q) = t {
            return q.preds.is_empty().then(|| q.ty.clone());
        }
        let c = self.ctor_of(t.head_con().filter(|c| *c != NATURAL)?)?;
        if !c.is_newtype {
            return None;
        }
        let mut fields = self.fields(c, t)?;
        fields.pop()
    }

    /// The types of the fields of `c` in a value of type `t`. The type variables that `t` does
    /// not decide stay `Gen`.
    fn fields(&self, c: &CtorInfo, t: &Ty) -> Option<Vec<Ty>> {
        let (fields, result) = split_fun(&c.scheme.ty, c.arity);
        let params = result.spine().1;
        let args = t.spine().1;
        // A field after which the type takes more arguments has them, too.
        let (args, more) = args.split_at_checked(params.len())?;
        let at = |g: u32| match params.iter().position(|p| **p == Ty::Gen(g)) {
            Some(i) => args[i].clone(),
            None => Ty::Gen(g),
        };
        let more: Vec<Ty> = more.iter().map(|t| (*t).clone()).collect();
        let field = |f: &Ty| tapps(f.map_gen(&at), more.clone());
        Some(fields.iter().map(field).collect())
    }

    /// Whether a value of the type `name` has a part whose type depends on the parameter `i`.
    fn uses(&self, name: &str, i: usize, seen: &mut Vec<(String, usize)>) -> bool {
        let at = (name.to_owned(), i);
        if seen.contains(&at) {
            return false;
        }
        seen.push(at);
        let Some(first) = self.ctor_of(name) else {
            // Only the modules of the compiler have types whose values no declaration tells.
            return label_parameter(name) != Some(i);
        };
        let ctors = first.siblings.iter();
        ctors
            .filter_map(|n| self.prog.ctors.get(&(first.module.clone(), n.clone())))
            .any(|c| {
                let (fields, result) = split_fun(&c.scheme.ty, c.arity);
                let Some(Ty::Gen(g)) = result.spine().1.get(i).copied() else {
                    return false;
                };
                fields.iter().any(|f| self.uses_gen(f, *g, seen))
            })
    }

    fn uses_gen(&self, t: &Ty, g: u32, seen: &mut Vec<(String, usize)>) -> bool {
        if let Ty::Forall(q) = t {
            return self.uses_gen(&q.ty, g, seen);
        }
        let (head, args) = t.spine();
        *head == Ty::Gen(g)
            || args.iter().enumerate().any(|(i, a)| {
                let counts = head.head_con().is_none_or(|c| self.uses(c, i, seen));
                counts && self.uses_gen(a, g, seen)
            })
    }

    /// Whether `t` is not the type of values: a constraint, a literal, or a type constructor
    /// that takes more arguments.
    fn is_no_type(&self, t: &Ty) -> bool {
        let (head, args) = t.spine();
        let Ty::Con(c) = head else {
            return false;
        };
        let takes = match c.as_str() {
            "->" => 2,
            "[]" => 1,
            _ => self.ctor_of(c).map_or(0, |ctor| {
                split_fun(&ctor.scheme.ty, ctor.arity).1.spine().1.len()
            }),
        };
        self.prog.classes.contains_key(c)
            || c.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '"' | '\''))
            || args.len() < takes
    }

    /// Whether the values of `a` and `b` are the same, as arguments of one type constructor.
    fn fits(&mut self, a: &Ty, b: &Ty) -> bool {
        let known = |t: &Ty| !self.is_unknown(t) && !is_unit(t);
        if a == b || !known(a) || !known(b) || (is_raw_64(a) && is_raw_64(b)) {
            return true;
        }
        let pair = (a.clone(), b.clone());
        if self.pairs.contains(&pair) {
            return true;
        }
        if self.pairs.len() >= MAX_PAIRS {
            return false;
        }
        self.pairs.push(pair);
        let result = self.has_same_head(a, b)
            || match (self.open(a), self.open(b)) {
                (None, None) => false,
                (x, y) => self.fits(x.as_ref().unwrap_or(a), y.as_ref().unwrap_or(b)),
            };
        self.pairs.pop();
        result
    }

    /// Whether `a` and `b` have one type constructor and arguments that fit.
    fn has_same_head(&mut self, a: &Ty, b: &Ty) -> bool {
        if let (Ty::Forall(p), Ty::Forall(q)) = (a, b) {
            let classes = |q: &Quantified| -> Vec<String> {
                q.preds.iter().map(|p| p.class.clone()).collect()
            };
            return classes(p) == classes(q) && self.fits(&p.ty, &q.ty);
        }
        let ((ha, xs), (hb, ys)) = (a.spine(), b.spine());
        let Some(c) = ha.head_con().filter(|_| ha == hb && xs.len() == ys.len()) else {
            return false;
        };
        xs.iter().zip(&ys).enumerate().all(|(i, (x, y))| {
            self.is_no_type(x)
                || self.is_no_type(y)
                || !self.uses(c, i, &mut Vec::new())
                || self.fits(x, y)
        })
    }

    /// The constructors of the data types `a` and `b` in pairs, if they have the same fields.
    fn has_same_ctors(&mut self, a: &Ty, b: &Ty) -> bool {
        let ctors = |t: &Ty| -> Option<Vec<Arc<CtorInfo>>> {
            let first = self.ctor_of(t.head_con()?)?;
            let ctor = |n: &String| self.prog.ctors.get(&(first.module.clone(), n.clone()));
            first.siblings.iter().map(|n| ctor(n).cloned()).collect()
        };
        let (Some(xs), Some(ys)) = (ctors(a), ctors(b)) else {
            return false;
        };
        xs.len() == ys.len()
            && xs.iter().zip(&ys).all(|(x, y)| {
                let (Some(fx), Some(fy)) = (self.fields(x, a), self.fields(y, b)) else {
                    return false;
                };
                x.scheme.preds.len() == y.scheme.preds.len()
                    && fx.len() == fy.len()
                    && fx.iter().zip(&fy).all(|(s, t)| self.fits(s, t))
            })
    }

    /// The class whose only method has the type `method`, if `from` is `C t => s` and `to` is a
    /// function from the type of the method to `s`.
    fn dictionary_class(&mut self, from: &Ty, to: &Ty) -> Option<String> {
        let Ty::Forall(q) = from else {
            return None;
        };
        let (method, result) = to.as_fun()?;
        let [pred] = &q.preds[..] else {
            return None;
        };
        let class = self.prog.classes.get(&pred.class)?;
        let [(_, scheme)] = &class.methods[..] else {
            return None;
        };
        let is_plain = class.supers.is_empty()
            && class.equalities.is_empty()
            && scheme.preds.is_empty()
            && scheme.equalities.is_empty();
        let declared = scheme.ty.map_gen(&|g| match pred.args.get(g as usize) {
            Some(t) => t.clone(),
            None => Ty::Gen(g),
        });
        let name = class.name.clone();
        // `constraints` gives an `Integer` to `KnownNat`, whose method is a `Natural`.
        let is_number =
            is_exact(method) && self.open(&declared).is_some_and(|inner| is_exact(&inner));
        let fits = (is_number || self.fits(method, &declared)) && self.fits(result, &q.ty);
        (is_plain && fits).then_some(name)
    }

    /// `None` if the types are represented differently.
    fn plan(&mut self, from: &Ty, to: &Ty, checked: bool) -> Option<CoercePlan> {
        let (mut a, mut b) = (from.clone(), to.clone());
        for _ in 0..MAX_PAIRS {
            if self.is_unknown(&a) || self.is_unknown(&b) {
                return Some(CoercePlan::Boundary);
            }
            if a == b || self.has_same_head(&a, &b) {
                return Some(CoercePlan::Same);
            }
            match (self.open(&a), self.open(&b)) {
                (None, None) => break,
                (x, y) => (a, b) = (x.unwrap_or(a), y.unwrap_or(b)),
            }
        }
        // `coerce` only goes through `newtype`.
        if checked {
            return None;
        }
        let is_bytes = |t: &Ty| t.head_con().is_some_and(|c| BYTE_ARRAYS.contains(&c));
        if is_unit(&a) || is_unit(&b) {
            Some(CoercePlan::Boundary)
        } else if (is_bytes(&a) && is_bytes(&b))
            || (is_raw_64(&a) && is_raw_64(&b))
            || (is_exact(&a) && is_exact(&b))
        {
            Some(CoercePlan::Same)
        } else if is_exact(&a) && is_raw_64(&b) {
            Some(CoercePlan::ExactToRaw)
        } else if is_raw_64(&a) && is_exact(&b) {
            let natural = b.head_con() == Some(NATURAL);
            Some(CoercePlan::RawToExact { natural })
        } else if let Some(class) = self.dictionary_class(&a, &b) {
            Some(CoercePlan::WithDict { class })
        } else {
            let retag = a.head_con() != b.head_con() && self.has_same_ctors(&a, &b);
            retag.then_some(CoercePlan::Retag { from: a, to: b })
        }
    }
}

impl Lw<'_> {
    /// The use `o` of a coercion applied to `args`, or `None` if `o` is another function. The
    /// library is written for the representation of mimoid, and is not checked.
    pub(super) fn coercion(&mut self, o: &Occ, args: &[E]) -> R<Option<E>> {
        if self.is_lib || !is_coercion(o) {
            return Ok(None);
        }
        let (from, to) = o.ty.as_fun().ok_or("internal: a coercion has no arrow")?;
        let mut shapes = Shapes {
            prog: self.prog,
            pairs: Vec::new(),
        };
        let plan = shapes.plan(from, to, o.name == "coerce").ok_or_else(|| {
            format!(
                "{} from '{}' to '{}' is not supported: the two types are represented differently{}",
                o.name,
                display_ty(from),
                display_ty(to),
                cast_hint(from, to)
            )
        })?;
        if let Some((x, rest)) = args.split_first() {
            let value = self.coerced(plan, x.clone())?;
            return Ok(Some(self.call_value(value, rest.to_vec())));
        }
        let x = self.fresh("_x");
        let body = self.coerced(plan, var(x.clone()))?;
        Ok(Some(self.make_lambda(vec![x], body)))
    }

    fn coerced(&mut self, plan: CoercePlan, x: E) -> R<E> {
        Ok(match plan {
            CoercePlan::Same => x,
            CoercePlan::Boundary => E::BuiltinCall {
                name: REINTERPRET_BUILTIN.to_owned(),
                args: vec![force(x)],
            },
            CoercePlan::ExactToRaw => {
                self.prelude_call("prim'integerToIntWrap", Vec::new(), vec![x])?
            }
            CoercePlan::RawToExact { natural: true } => {
                self.prelude_call("prim'wordBitsToInteger", Vec::new(), vec![x])?
            }
            CoercePlan::RawToExact { natural: false } => {
                self.prim_apply("prim'intToInteger", vec![x])?
            }
            CoercePlan::WithDict { class } => {
                let mut binds = Vec::new();
                let f = self.delay(x, &mut binds);
                let method = self.fresh("_m");
                let name = dict_ctor_name(&class);
                let dict = con(ctor_hash(&name), name, vec![var(method.clone())]);
                let body = self.call_value(f, vec![dict]);
                wrap(binds, self.make_lambda(vec![method], body))
            }
            CoercePlan::Retag { from, to } => self.retag(&from, &to, x)?,
        })
    }

    /// The value `x` of the data type `from` with the constructors of `to`.
    fn retag(&mut self, from: &Ty, to: &Ty, x: E) -> R<E> {
        let missing = "internal: a coerced type has no constructors";
        let from = self.ctors_of(from).ok_or(missing)?;
        let to = self.ctors_of(to).ok_or(missing)?;
        if let [Ctor::Bool(first), _] = from[..] {
            let [a, b] = [0, 1].map(|i: usize| self.build_con(&to[i], Vec::new()));
            let (yes, no) = if first { (a, b) } else { (b, a) };
            return Ok(if_else(force(x), yes, no));
        }
        let mut alts = Vec::new();
        for (c, d) in from.iter().zip(&to) {
            let (tag, name) = c.heap().ok_or("internal: a constructor without a tag")?;
            let fields: Vec<String> = (0..c.arity()).map(|_| self.fresh("_p")).collect();
            let values = fields.iter().map(var).collect();
            alts.push(alt(tag, &name, fields, self.build_con(d, values)));
        }
        Ok(case_expr(force(x), alts, None))
    }
}
