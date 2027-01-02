//! The numbers and the bounds of Scala (ADR 0312).

use super::{LowerCtx, TypedExpr, bind_all};
use crate::runtime;
use crate::typeck::infer::{BIG_INT, is_integral, promoted};
use mimoid::frontend_ir::{FrontendExpr, PrimOp};
use mimoid_lang_common::exact;
use mimoid_lang_common::ir::{
    and, app, float_lit, host_call, if_else, int, let_in, make_con, prim, unit, var, while_loop,
};
use mimoid_lang_common::names::{ModulePath, qualified_symbol};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::read_number::low_word;
use mimoid_lang_common::types::Ty;
use mimoid_lang_common::width;

/// The function `name` of the embedded library.
fn library(name: &str) -> String {
    qualified_symbol(&ModulePath::from_dotted("scala.runtime.Numbers"), name)
}

fn con(name: &str) -> Ty {
    Ty::Con(name.to_owned())
}

/// The constants of the types of numbers.
pub(super) fn constant(path: &str) -> Option<TypedExpr> {
    let path = path.strip_prefix("scala.").unwrap_or(path);
    let whole = |ty: &str, n: i64| {
        let value = TypedExpr::scalar(int(n)).with_ty(con(ty));
        Some(TypedExpr {
            full: con(ty),
            ..value
        })
    };
    let real = |x: f64| Some(TypedExpr::float(float_lit(x)));
    let single = |x: f32| Some(TypedExpr::single(float_lit(x.into())));
    match path {
        "Byte.MaxValue" => whole("Byte", i8::MAX.into()),
        "Byte.MinValue" => whole("Byte", i8::MIN.into()),
        "Short.MaxValue" => whole("Short", i16::MAX.into()),
        "Short.MinValue" => whole("Short", i16::MIN.into()),
        "Char.MaxValue" => whole("Char", u16::MAX.into()),
        "Char.MinValue" => whole("Char", 0),
        "Int.MaxValue" | "java.lang.Integer.MAX_VALUE" => whole("Int", i32::MAX.into()),
        "Int.MinValue" | "java.lang.Integer.MIN_VALUE" => whole("Int", i32::MIN.into()),
        "Long.MaxValue" | "java.lang.Long.MAX_VALUE" => whole("Long", i64::MAX),
        "Long.MinValue" | "java.lang.Long.MIN_VALUE" => whole("Long", i64::MIN),
        "Double.MaxValue" => real(f64::MAX),
        "Double.MinValue" => real(f64::MIN),
        "Double.MinPositiveValue" => real(f64::from_bits(1)),
        "Double.NaN" => real(f64::NAN),
        "Double.PositiveInfinity" => real(f64::INFINITY),
        "Double.NegativeInfinity" => real(f64::NEG_INFINITY),
        "Float.MaxValue" => single(f32::MAX),
        "Float.MinValue" => single(f32::MIN),
        "Float.MinPositiveValue" => single(f32::from_bits(1)),
        "Float.NaN" => single(f32::NAN),
        "Float.PositiveInfinity" => single(f32::INFINITY),
        "Float.NegativeInfinity" => single(f32::NEG_INFINITY),
        _ => None,
    }
}

pub(crate) fn constant_type(path: &str) -> Option<Ty> {
    constant(path).map(|e| e.known_type())
}

/// `e` as a value of the integer type `ty`.
fn narrow(ty: &str, e: FrontendExpr) -> FrontendExpr {
    let (bits, signed) = match ty {
        "Byte" => (8, true),
        "Short" => (16, true),
        "Char" => (16, false),
        "Int" => (32, true),
        _ => return e,
    };
    width::wrap(bits, signed, e)
}

impl TypedExpr {
    /// A `Float`. A `Double` holds the value, and each operation rounds its result.
    pub(super) fn single(e: FrontendExpr) -> Self {
        Self {
            full: con("Float"),
            ..Self::float(e)
        }
    }

    pub(super) fn is_single(&self) -> bool {
        self.full == con("Float")
    }
}

impl LowerCtx {
    /// `e.toFloat`
    pub(super) fn single_of(&self, e: TypedExpr) -> TypedExpr {
        if e.is_single() {
            e
        } else if e.is_float {
            TypedExpr::single(runtime::single(e.expr))
        } else {
            TypedExpr::single(runtime::integer_single(e.expr))
        }
    }

    /// Two numbers that are both a `Float` if one is and the other is not a `Double`.
    pub(super) fn as_singles(&self, l: TypedExpr, r: TypedExpr) -> (TypedExpr, TypedExpr) {
        if promoted(&l.known_type(), &r.known_type()) == Some(con("Float")) {
            (self.single_of(l), self.single_of(r))
        } else {
            (l, r)
        }
    }

    /// `e.toInt`, and the conversions to the other types of integers.
    pub(super) fn integer_of(&mut self, e: TypedExpr, ty: &str) -> TypedExpr {
        let value = if e.is_float && ty == "Long" {
            // The core gives the nearest `Long`, and 0 for a `NaN`.
            prim(PrimOp::FloatToInt, vec![e.expr])
        } else if e.is_float {
            let n = self.fresh.fresh("_n");
            let bound = |op, limit: i32, rest| {
                let limit = || int(limit.into());
                if_else(prim(op, vec![var(&n), limit()]), limit(), rest)
            };
            let clamped = bound(PrimOp::Gt, i32::MAX, bound(PrimOp::Lt, i32::MIN, var(&n)));
            let value = let_in(&n, prim(PrimOp::FloatToInt, vec![e.expr]), clamped);
            if ty == "Int" {
                value
            } else {
                narrow(ty, value)
            }
        } else {
            let from = e.known_type();
            let fits = match from.head_con().unwrap_or_default() {
                own if own == ty => true,
                "Byte" => matches!(ty, "Short" | "Int" | "Long"),
                "Short" | "Char" => matches!(ty, "Int" | "Long"),
                "Int" => ty == "Long",
                // Another value of an unknown type is taken as an `Int` (ADR 0305).
                "Long" => false,
                _ => matches!(ty, "Int" | "Long"),
            };
            if fits { e.expr } else { narrow(ty, e.expr) }
        };
        TypedExpr::scalar(value).with_ty(con(ty))
    }

    /// `math.round(e)`: the nearest `Long`, and the upper one of two that are as near.
    pub(super) fn rounded(&mut self, e: TypedExpr) -> TypedExpr {
        let x = self.fresh.fresh("_x");
        let n = self.fresh.fresh("_n");
        let rest = self.fresh.fresh("_rest");
        let whole = |x: &str| prim(PrimOp::FloatToInt, vec![var(x)]);
        let step = |op, by: i64| prim(op, vec![var(&n), int(by)]);
        let nearest = if_else(
            prim(PrimOp::FGe, vec![var(&rest), float_lit(0.5)]),
            step(PrimOp::Add, 1),
            if_else(
                prim(PrimOp::FLt, vec![var(&rest), float_lit(-0.5)]),
                step(PrimOp::Sub, 1),
                var(&n),
            ),
        );
        let below = prim(PrimOp::IntToFloat, vec![var(&n)]);
        let difference = prim(PrimOp::FSub, vec![var(&x), below]);
        let small = let_in(&n, whole(&x), let_in(&rest, difference, nearest));
        // A larger number is whole. The core gives the nearest `Long`, and 0 for a `NaN`.
        let size = prim(PrimOp::FAbs, vec![var(&x)]);
        let is_small = prim(PrimOp::FLt, vec![size, float_lit(2_f64.powi(52))]);
        if e.is_single() {
            // An `Int`. No `Float` is between two numbers and a half, unless it is below `2^23`.
            let near = TypedExpr::float(prim(PrimOp::IntToFloat, vec![small]));
            let held = |expr| TypedExpr::float(expr);
            let near = self.integer_of(near, "Int");
            let far = self.integer_of(held(var(&x)), "Int");
            let value = let_in(&x, e.expr, if_else(is_small, near.expr, far.expr));
            return TypedExpr::scalar(value).with_ty(con("Int"));
        }
        let value = let_in(&x, e.expr, if_else(is_small, small, whole(&x)));
        TypedExpr::scalar(value).with_ty(con("Long"))
    }

    /// `l / r` or `l % r` of integers, which `divide` computes.
    pub(super) fn checked_division(
        &mut self,
        l: TypedExpr,
        r: TypedExpr,
        divide: impl FnOnce(TypedExpr, TypedExpr) -> Option<TypedExpr>,
    ) -> Option<TypedExpr> {
        if matches!(r.expr, FrontendExpr::IntLit(n) if n != 0) {
            return divide(l, r);
        }
        let (x, y) = (self.fresh.fresh("_x"), self.fresh.fresh("_y"));
        let lets = vec![(x.clone(), l.expr), (y.clone(), r.expr)];
        let held = |v: &str, e: TypedExpr| TypedExpr { expr: var(v), ..e };
        let l = held(&x, TypedExpr { expr: int(0), ..l }); // default: replaced at once
        let r = held(&y, TypedExpr { expr: int(0), ..r }); // default: replaced at once
        let value = divide(l, r)?;
        // default: the divisor of the failure
        let is_zero = prim(PrimOp::Eq, vec![var(&y), int(0)]);
        let failure = app(library("divideByZero"), Vec::new());
        Some(TypedExpr {
            expr: bind_all(lets, if_else(is_zero, failure, value.expr)),
            ..value
        })
    }

    /// The access `op` of the element `index` of `whole`, after `lets`.
    fn checked_access(
        &mut self,
        whole: FrontendExpr,
        index: FrontendExpr,
        size: PrimOp,
        failure: &str,
        access: impl FnOnce(FrontendExpr, FrontendExpr) -> FrontendExpr,
    ) -> FrontendExpr {
        let (x, i) = (self.fresh.fresh("_whole"), self.fresh.fresh("_index"));
        let length = || prim(size, vec![var(&x)]);
        // Without a sign, an index below 0 is above every length.
        let inside = prim(PrimOp::ULt, vec![var(&i), length()]);
        let failed = app(library(failure), vec![var(&i), length()]);
        let body = if_else(inside, access(var(&x), var(&i)), failed);
        let_in(&x, whole, let_in(&i, index, body))
    }

    pub(super) fn array_get(&mut self, array: FrontendExpr, index: FrontendExpr) -> FrontendExpr {
        self.checked_access(array, index, PrimOp::ArrayLen, "noElement", |a, i| {
            prim(PrimOp::ArrayGet, vec![a, i])
        })
    }

    /// JDK arraycopy for the array representations that the front end can reconcile.
    pub(super) fn array_copy(
        &mut self,
        node: &CstNode,
        args: Vec<TypedExpr>,
    ) -> Result<TypedExpr, String> {
        let [src, start, dst, end, count]: [TypedExpr; 5] = args
            .try_into()
            .map_err(|_| super::unsupported_jdk_symbol(node, "java.lang.System.arraycopy"))?;
        let src_ty = src.known_type();
        let dst_ty = dst.known_type();
        let array = |ty: &Ty| ty.head_con() == Some("Array");
        let null = con("Null");
        let supported = (array(&src_ty) && (src_ty == dst_ty || dst_ty == null))
            || (array(&dst_ty) && src_ty == null)
            || (src_ty == null && dst_ty == null);
        if !supported {
            return Err(super::unsupported_jdk_symbol(
                node,
                "java.lang.System.arraycopy",
            ));
        }
        let [a, from, b, to, n] =
            ["_src", "_from", "_dst", "_to", "_count"].map(|name| self.fresh.fresh(name));
        let [cursor, backwards, index, written] =
            ["_cursor", "_backwards", "_offset", "_write"].map(|name| self.fresh.fresh(name));
        let length = |name: &str| prim(PrimOp::ArrayLen, vec![var(name)]);
        let fits = |name: &str, pos: &str| {
            and(
                prim(PrimOp::ULe, vec![var(pos), length(name)]),
                prim(
                    PrimOp::ULe,
                    vec![var(&n), prim(PrimOp::Sub, vec![length(name), var(pos)])],
                ),
            )
        };
        let current = || prim(PrimOp::RefGet, vec![var(&cursor)]);
        let add = |pos: &str, i| prim(PrimOp::Add, vec![var(pos), i]);
        let value = prim(PrimOp::ArrayGet, vec![var(&a), add(&from, var(&index))]);
        let set = prim(
            PrimOp::ArraySet,
            vec![var(&b), add(&to, var(&index)), value],
        );
        let advance = prim(
            PrimOp::RefSet,
            vec![var(&cursor), prim(PrimOp::Add, vec![current(), int(1)])],
        );
        let offset = if_else(
            var(&backwards),
            prim(
                PrimOp::Sub,
                vec![prim(PrimOp::Sub, vec![var(&n), int(1)]), current()],
            ),
            current(),
        );
        let body = let_in(index, offset, let_in(written, set, advance));
        let copy = let_in(
            backwards,
            prim(PrimOp::Lt, vec![var(&from), var(&to)]),
            let_in(
                cursor.clone(),
                prim(PrimOp::RefNew, vec![int(0)]),
                while_loop(prim(PrimOp::Lt, vec![current(), var(&n)]), body),
            ),
        );
        let copy = if_else(
            and(fits(&a, &from), fits(&b, &to)),
            copy,
            app(library("arrayCopyOutOfBounds"), Vec::new()),
        );
        let is_null = |name: &str| prim(PrimOp::Eq, vec![var(name), int(0)]);
        let failed = || app(library("arrayCopyNull"), Vec::new());
        let copy = if_else(is_null(&a), failed(), if_else(is_null(&b), failed(), copy));
        Ok(TypedExpr::scalar(bind_all(
            vec![
                (a, src.expr),
                (from, start.expr),
                (b, dst.expr),
                (to, end.expr),
                (n, count.expr),
            ],
            copy,
        )))
    }

    /// The index is looked at after `value` is computed, as in Java.
    pub(super) fn array_set(
        &mut self,
        array: FrontendExpr,
        index: FrontendExpr,
        value: FrontendExpr,
    ) -> FrontendExpr {
        let v = self.fresh.fresh("_value");
        let set = self.checked_access(array, index, PrimOp::ArrayLen, "noElement", |a, i| {
            prim(PrimOp::ArraySet, vec![a, i, var(&v)])
        });
        let_in(&v, value, set)
    }

    pub(super) fn char_at(&mut self, s: FrontendExpr, index: FrontendExpr) -> FrontendExpr {
        self.checked_access(s, index, PrimOp::StrLen, "noCharacter", |s, i| {
            prim(PrimOp::StrByteAt, vec![s, i])
        })
    }

    pub(super) fn substring(s: TypedExpr, args: Vec<FrontendExpr>) -> TypedExpr {
        let name = if args.len() == 1 {
            "substringFrom"
        } else {
            "substring"
        };
        let args = std::iter::once(s.expr).chain(args).collect();
        TypedExpr::text(app(library(name), args))
    }

    /// `BigInt(e)`, or an integer where a `BigInt` is needed.
    pub(super) fn big_int(&self, e: TypedExpr) -> TypedExpr {
        if e.class_sym.as_deref() == Some(BIG_INT) {
            return e;
        }
        let make = if e.is_text() { "readBigInt" } else { "bigInt" };
        TypedExpr::inst(app(library(make), vec![e.expr]), BIG_INT)
    }

    /// `l op r` if one of them is a `BigInt`.
    pub(super) fn big_infix(&self, l: &TypedExpr, op: &str, r: &TypedExpr) -> Option<TypedExpr> {
        let is_big = |e: &TypedExpr| e.class_sym.as_deref() == Some(BIG_INT);
        let fits = |e: &TypedExpr| is_big(e) || is_integral(&e.known_type());
        if !(is_big(l) || is_big(r)) || !fits(l) || !fits(r) {
            return None;
        }
        let method = |name: &str, l: TypedExpr, r: TypedExpr| {
            app(format!("{BIG_INT}__{name}"), vec![l.expr, r.expr])
        };
        let (l, r) = (l.clone(), r.clone());
        Some(match op {
            "<<" | ">>" if is_big(&l) => TypedExpr::inst(method(op, l, r), BIG_INT),
            "+" | "-" | "*" | "/" | "%" => {
                TypedExpr::inst(method(op, self.big_int(l), self.big_int(r)), BIG_INT)
            }
            "<" | "<=" | ">" | ">=" => {
                TypedExpr::boolean(method(op, self.big_int(l), self.big_int(r)))
            }
            "==" | "!=" => {
                let same = method("isSame", self.big_int(l), self.big_int(r));
                TypedExpr::boolean(if op == "==" {
                    same
                } else {
                    super::negate(same)
                })
            }
            _ => return None,
        })
    }

    /// The functions that only the embedded library calls.
    pub(super) fn number_builtin(&mut self, name: &str, args: &[TypedExpr]) -> Option<TypedExpr> {
        let name = name.strip_prefix("__mimoid_scala_")?;
        let mut args = args.iter().map(|a| a.expr.clone());
        let mut next = || args.next();
        let f = &mut self.fresh;
        let float = |e| Some(TypedExpr::float(e));
        if let Some(op) = name.strip_prefix("exact_") {
            let x = next()?;
            let y = next();
            let value = match op {
                "neg" => exact::neg(f, x),
                "bits" => exact::bit_length(x),
                "low" => low_word(f, x),
                "text" => return Some(TypedExpr::text(exact::show(f, x))),
                "add" => exact::add(f, x, y?),
                "sub" => exact::sub(f, x, y?),
                "mul" => exact::mul(f, x, y?),
                "quot" => exact::quot(x, y?),
                "rem" => exact::rem(x, y?),
                "shl" => exact::shl(x, y?),
                "shr" => exact::shr(x, y?),
                "lt" => return Some(TypedExpr::boolean(exact::cmp(f, PrimOp::Lt, x, y?))),
                "eq" => return Some(TypedExpr::boolean(exact::cmp(f, PrimOp::Eq, x, y?))),
                _ => return None,
            };
            return Some(TypedExpr::scalar(value));
        }
        match name {
            "exact" => {
                let n = next()?;
                Some(TypedExpr::scalar(exact::tag(f, n)))
            }
            "byte" => {
                let byte = prim(PrimOp::StrByteAt, vec![next()?, next()?]);
                Some(TypedExpr::scalar(byte).with_ty(con("Int")))
            }
            "slice" => {
                let slice = prim(PrimOp::StrSlice, vec![next()?, next()?, next()?]);
                Some(TypedExpr::text(slice))
            }
            "code_point_to_str" => Some(TypedExpr::text(prim(PrimOp::CharToStr, vec![next()?]))),
            "monotonic_now" => Some(
                TypedExpr::scalar(host_call(None, "rt_monotonic_now", Vec::new()))
                    .with_ty(con("Long")),
            ),
            "realtime_now" => Some(
                TypedExpr::scalar(host_call(None, "rt_realtime_now", Vec::new()))
                    .with_ty(con("Long")),
            ),
            "sleep_us" => Some(TypedExpr::scalar(let_in(
                "_",
                host_call(None, "rt_thread_delay", vec![next()?]),
                unit(),
            ))),
            "file_exists" => Some(TypedExpr::boolean(prim(
                PrimOp::Eq,
                vec![host_call(None, "rt_does_file_exist", vec![next()?]), int(1)],
            ))),
            "file_size" => Some(
                TypedExpr::scalar(host_call(None, "rt_file_size", vec![next()?]))
                    .with_ty(con("Long")),
            ),
            "read_file_into" => Some(
                TypedExpr::scalar(host_call(
                    None,
                    "rt_read_file_into",
                    vec![next()?, next()?, next()?],
                ))
                .with_ty(con("Long")),
            ),
            "bytes_new" => Some(TypedExpr::text(prim(PrimOp::BytesNew, vec![next()?]))),
            "env_get" => Some(read_into_opt(f, "rt_env_into", Some(next()?))),
            "cwd" => Some(read_into_opt(f, "rt_cwd_into", None)),
            "home_dir" => Some(read_into_opt(f, "rt_home_into", None)),
            "realpath" => Some(read_into_opt(f, "rt_realpath_into", Some(next()?))),
            "arg_into" => Some(read_into_opt(f, "rt_arg_into", Some(next()?))),
            "nan" => float(float_lit(f64::NAN)),
            "infinity" => float(float_lit(f64::INFINITY)),
            "ratio" => float(crate::runtime::ratio(next()?, next()?)),
            "read" => float(crate::runtime::read_double(next()?, f)),
            _ => None,
        }
    }
}

/// Calls a `rt_*_into` host effect using the two-step size/fill protocol and returns `Option[String]`.
fn read_into_opt(
    f: &mut mimoid_lang_common::ir::Fresh,
    op: &str,
    prefix_arg: Option<FrontendExpr>,
) -> TypedExpr {
    let opt_ty = Ty::app(con("Option"), con("String"));
    let empty_buf = prim(PrimOp::BytesNew, vec![int(0)]);
    let mut probe_args = Vec::new();
    let arg_var = prefix_arg.as_ref().map(|_| f.fresh("_arg"));
    if let Some(ref av) = arg_var {
        probe_args.push(var(av));
    }
    probe_args.push(empty_buf);
    probe_args.push(int(0));

    let len_v = f.fresh("_rlen");
    let buf_v = f.fresh("_rbuf");
    let mut fill_args = Vec::new();
    if let Some(ref av) = arg_var {
        fill_args.push(var(av));
    }
    fill_args.push(var(&buf_v));
    fill_args.push(var(&len_v));

    let filled = let_in(
        &buf_v,
        prim(PrimOp::BytesNew, vec![var(&len_v)]),
        let_in(
            "_",
            host_call(None, op, fill_args),
            make_con(super::TAG_SOME, "Some", vec![var(&buf_v)]),
        ),
    );
    let checked = let_in(
        &len_v,
        host_call(None, op, probe_args),
        if_else(
            prim(PrimOp::Lt, vec![var(&len_v), int(0)]),
            make_con(super::TAG_NONE, "None", Vec::new()),
            filled,
        ),
    );
    let expr = match (arg_var, prefix_arg) {
        (Some(av), Some(arg)) => let_in(av, arg, checked),
        _ => checked,
    };
    TypedExpr::scalar(expr).with_ty(opt_ty)
}
