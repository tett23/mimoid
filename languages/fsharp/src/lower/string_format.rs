//! .NET composite formatting: `System.String.Format(format, ...)` and
//! `System.Text.StringBuilder.AppendFormat(format, ...)`.

use super::exceptions::{FORMAT, raise};
use super::{
    LowerCtx, TAG_CONS, TAG_NIL, TAG_TUPLE2, TAG_TUPLE3, TAG_TUPLE4, TypedExpr, case_expr, error_at,
};
use crate::typeck::{STRING, STRING_BUILDER, is_integer, tuple_items};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp as P};
use mimoid_lang_common::ir::{
    app, bool_lit, if_else, int, let_in, make_con, p1, p2, prim, str_lit, var,
};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;

fn and(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    if_else(a, b, bool_lit(false))
}

fn or(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    if_else(a, bool_lit(true), b)
}

fn is_digit(bv: &str) -> FrontendExpr {
    and(p2(P::Ge, var(bv), int(48)), p2(P::Le, var(bv), int(57)))
}

fn byte_at(s: &str, idx: FrontendExpr) -> FrontendExpr {
    p2(P::StrByteAt, var(s), idx)
}

fn slice(s: &str, start: FrontendExpr, len: FrontendExpr) -> FrontendExpr {
    prim(P::StrSlice, vec![var(s), start, len])
}

/// Mask bits for unsigned hexadecimal formatting matching .NET `int`/`int64` width.
fn hex_mask_for_ty(ty: Option<&Ty>) -> Option<bool> {
    let ty = ty?;
    if !is_integer(ty) {
        return None;
    }
    let is_64 = matches!(
        ty.head_con(),
        Some("int64" | "uint64" | "nativeint" | "unativeint")
    );
    Some(is_64)
}

impl LowerCtx {
    /// Emit a runtime list of `_Tuple4(is_int: bool, int_val: int, is_64: bool, str_val: string)`.
    fn build_format_items(
        &mut self,
        fields: Vec<FrontendExpr>,
        tys: &[Ty],
    ) -> Result<FrontendExpr, String> {
        let mut acc = make_con(TAG_NIL, "Nil", Vec::new());
        for (i, expr) in fields.into_iter().enumerate().rev() {
            let ty = tys.get(i);
            let is_str = ty.is_some_and(|t| *t == Ty::con(STRING));
            let tmp = self.fresh.fresh("_fmi");
            let str_expr = self.concat_item(var(&tmp), ty, is_str)?;
            let item = match hex_mask_for_ty(ty) {
                Some(is_64) => let_in(
                    tmp.clone(),
                    expr,
                    make_con(
                        TAG_TUPLE4,
                        "_Tuple4",
                        vec![bool_lit(true), var(&tmp), bool_lit(is_64), str_expr],
                    ),
                ),
                None => let_in(
                    tmp.clone(),
                    expr,
                    make_con(
                        TAG_TUPLE4,
                        "_Tuple4",
                        vec![bool_lit(false), int(0), bool_lit(false), str_expr],
                    ),
                ),
            };
            acc = make_con(TAG_CONS, "_Cons", vec![item, acc]);
        }
        Ok(acc)
    }

    /// Runtime helper for composite format strings (`{{`, `}}`, `{index[,align][:spec]}`).
    fn string_format_runtime(&mut self) -> String {
        let null_exn = raise("System.ArgumentNullException", str_lit("format"));
        let fmt_exn = raise(FORMAT, str_lit("Input string was not in a correct format."));
        let idx_exn = raise(
            FORMAT,
            str_lit(
                "Index (zero based) must be greater than or equal to zero and less than the size of the argument list.",
            ),
        );
        self.runtime("string_format", |ctx, name| {
            let list_nth = format!("{name}__nth");
            let parse_uint = format!("{name}__uint");
            let find_close = format!("{name}__close");
            let pad_rep = format!("{name}__rep");
            let to_hex = format!("{name}__hex");
            let fmt_one = format!("{name}__one");
            let align_fn = format!("{name}__align");
            let scan_fn = format!("{name}__scan");

            // `list_nth(xs, idx)` -> `_Tuple4(...)` or raises `FormatException`.
            ctx.define(
                &list_nth,
                &["xs", "idx"],
                case_expr(
                    var("xs"),
                    vec![
                        FrontendAlt {
                            tag: TAG_NIL,
                            ctor_name: "Nil".to_owned(),
                            bindings: Vec::new(),
                            body: idx_exn.clone(),
                        },
                        FrontendAlt {
                            tag: TAG_CONS,
                            ctor_name: "_Cons".to_owned(),
                            bindings: vec!["h".to_owned(), "tl".to_owned()],
                            body: if_else(
                                p2(P::Eq, var("idx"), int(0)),
                                var("h"),
                                app(&list_nth, vec![var("tl"), p2(P::Sub, var("idx"), int(1))]),
                            ),
                        },
                    ],
                    None,
                ),
            );

            // Parse non-negative decimal digits in `s[i..n]`; returns `_Tuple3(end, val, cnt)`.
            ctx.define(
                &parse_uint,
                &["s", "n", "i", "acc", "cnt"],
                if_else(
                    p2(P::Ge, var("i"), var("n")),
                    make_con(
                        TAG_TUPLE3,
                        "_Tuple3",
                        vec![var("i"), var("acc"), var("cnt")],
                    ),
                    let_in(
                        "b",
                        byte_at("s", var("i")),
                        if_else(
                            is_digit("b"),
                            app(
                                &parse_uint,
                                vec![
                                    var("s"),
                                    var("n"),
                                    p2(P::Add, var("i"), int(1)),
                                    p2(
                                        P::Add,
                                        p2(P::Mul, var("acc"), int(10)),
                                        p2(P::Sub, var("b"), int(48)),
                                    ),
                                    p2(P::Add, var("cnt"), int(1)),
                                ],
                            ),
                            make_con(
                                TAG_TUPLE3,
                                "_Tuple3",
                                vec![var("i"), var("acc"), var("cnt")],
                            ),
                        ),
                    ),
                ),
            );

            // Find index of `}` starting at `i`; returns `-1` if missing.
            ctx.define(
                &find_close,
                &["s", "n", "i"],
                if_else(
                    p2(P::Ge, var("i"), var("n")),
                    int(-1),
                    if_else(
                        p2(P::Eq, byte_at("s", var("i")), int(125)),
                        var("i"),
                        app(
                            &find_close,
                            vec![var("s"), var("n"), p2(P::Add, var("i"), int(1))],
                        ),
                    ),
                ),
            );

            // Repeat single-char string `ch` `k` times.
            ctx.define(
                &pad_rep,
                &["ch", "k", "acc"],
                if_else(
                    p2(P::Le, var("k"), int(0)),
                    var("acc"),
                    app(
                        &pad_rep,
                        vec![
                            var("ch"),
                            p2(P::Sub, var("k"), int(1)),
                            p2(P::Append, var("acc"), var("ch")),
                        ],
                    ),
                ),
            );

            // Convert unsigned integer `v` to hex string using `LShr` (terminates even for bit 63 set).
            ctx.define(
                &to_hex,
                &["v", "upper", "acc"],
                if_else(
                    p2(P::Eq, var("v"), int(0)),
                    var("acc"),
                    let_in(
                        "d",
                        p2(P::BitAnd, var("v"), int(15)),
                        let_in(
                            "ch",
                            if_else(
                                p2(P::Lt, var("d"), int(10)),
                                p2(P::Add, var("d"), int(48)),
                                p2(P::Add, var("d"), if_else(var("upper"), int(55), int(87))),
                            ),
                            app(
                                &to_hex,
                                vec![
                                    p2(P::LShr, var("v"), int(4)),
                                    var("upper"),
                                    p2(P::Append, p1(P::CharToStr, var("ch")), var("acc")),
                                ],
                            ),
                        ),
                    ),
                ),
            );

            // Apply format specifier `spec` to item `(is_int, iv, is_64, sv)`.
            let hex_body = |upper: bool| {
                case_expr(
                    app(
                        &parse_uint,
                        vec![var("spec"), var("sn"), int(1), int(0), int(0)],
                    ),
                    vec![FrontendAlt {
                        tag: TAG_TUPLE3,
                        ctor_name: "_Tuple3".to_owned(),
                        bindings: vec!["end".to_owned(), "width".to_owned(), "_cnt".to_owned()],
                        body: if_else(
                            p2(P::Ne, var("end"), var("sn")),
                            var("sv"),
                            let_in(
                                "uv",
                                if_else(
                                    var("is_64"),
                                    var("iv"),
                                    p2(P::BitAnd, var("iv"), int(0xFFFF_FFFF)),
                                ),
                                let_in(
                                    "raw",
                                    if_else(
                                        p2(P::Eq, var("uv"), int(0)),
                                        str_lit("0"),
                                        app(&to_hex, vec![var("uv"), bool_lit(upper), str_lit("")]),
                                    ),
                                    let_in(
                                        "pad",
                                        p2(P::Sub, var("width"), p1(P::StrLen, var("raw"))),
                                        p2(
                                            P::Append,
                                            app(
                                                &pad_rep,
                                                vec![str_lit("0"), var("pad"), str_lit("")],
                                            ),
                                            var("raw"),
                                        ),
                                    ),
                                ),
                            ),
                        ),
                    }],
                    None,
                )
            };
            let dec_body = case_expr(
                app(
                    &parse_uint,
                    vec![var("spec"), var("sn"), int(1), int(0), int(0)],
                ),
                vec![FrontendAlt {
                    tag: TAG_TUPLE3,
                    ctor_name: "_Tuple3".to_owned(),
                    bindings: vec!["end".to_owned(), "width".to_owned(), "_cnt".to_owned()],
                    body: if_else(
                        p2(P::Ne, var("end"), var("sn")),
                        var("sv"),
                        let_in(
                            "is_neg",
                            p2(P::Lt, var("iv"), int(0)),
                            let_in(
                                "digits",
                                if_else(
                                    var("is_neg"),
                                    slice(
                                        "sv",
                                        int(1),
                                        p2(P::Sub, p1(P::StrLen, var("sv")), int(1)),
                                    ),
                                    var("sv"),
                                ),
                                let_in(
                                    "pad",
                                    p2(P::Sub, var("width"), p1(P::StrLen, var("digits"))),
                                    p2(
                                        P::Append,
                                        if_else(var("is_neg"), str_lit("-"), str_lit("")),
                                        p2(
                                            P::Append,
                                            app(
                                                &pad_rep,
                                                vec![str_lit("0"), var("pad"), str_lit("")],
                                            ),
                                            var("digits"),
                                        ),
                                    ),
                                ),
                            ),
                        ),
                    ),
                }],
                None,
            );
            ctx.define(
                &fmt_one,
                &["item", "spec"],
                case_expr(
                    var("item"),
                    vec![FrontendAlt {
                        tag: TAG_TUPLE4,
                        ctor_name: "_Tuple4".to_owned(),
                        bindings: vec![
                            "is_int".to_owned(),
                            "iv".to_owned(),
                            "is_64".to_owned(),
                            "sv".to_owned(),
                        ],
                        body: let_in(
                            "sn",
                            p1(P::StrLen, var("spec")),
                            if_else(
                                or(
                                    if_else(var("is_int"), bool_lit(false), bool_lit(true)),
                                    p2(P::Eq, var("sn"), int(0)),
                                ),
                                var("sv"),
                                let_in(
                                    "k",
                                    byte_at("spec", int(0)),
                                    if_else(
                                        p2(P::Eq, var("k"), int(120)),
                                        hex_body(false),
                                        if_else(
                                            p2(P::Eq, var("k"), int(88)),
                                            hex_body(true),
                                            if_else(
                                                or(
                                                    p2(P::Eq, var("k"), int(100)),
                                                    p2(P::Eq, var("k"), int(68)),
                                                ),
                                                dec_body,
                                                var("sv"),
                                            ),
                                        ),
                                    ),
                                ),
                            ),
                        ),
                    }],
                    None,
                ),
            );

            // Pad formatted string `txt` according to signed `align`.
            ctx.define(
                &align_fn,
                &["txt", "align"],
                if_else(
                    p2(P::Gt, var("align"), int(0)),
                    let_in(
                        "pad",
                        p2(P::Sub, var("align"), p1(P::StrLen, var("txt"))),
                        p2(
                            P::Append,
                            app(&pad_rep, vec![str_lit(" "), var("pad"), str_lit("")]),
                            var("txt"),
                        ),
                    ),
                    if_else(
                        p2(P::Lt, var("align"), int(0)),
                        let_in(
                            "pad",
                            p2(
                                P::Sub,
                                p2(P::Sub, int(0), var("align")),
                                p1(P::StrLen, var("txt")),
                            ),
                            p2(
                                P::Append,
                                var("txt"),
                                app(&pad_rep, vec![str_lit(" "), var("pad"), str_lit("")]),
                            ),
                        ),
                        var("txt"),
                    ),
                ),
            );

            let parse_placeholder = case_expr(
                app(
                    &parse_uint,
                    vec![
                        var("s"),
                        var("n"),
                        p2(P::Add, var("i"), int(1)),
                        int(0),
                        int(0),
                    ],
                ),
                vec![FrontendAlt {
                    tag: TAG_TUPLE3,
                    ctor_name: "_Tuple3".to_owned(),
                    bindings: vec!["p".to_owned(), "idx".to_owned(), "icnt".to_owned()],
                    body: if_else(
                        or(
                            p2(P::Eq, var("icnt"), int(0)),
                            p2(P::Ge, var("p"), var("n")),
                        ),
                        fmt_exn.clone(),
                        let_in(
                            "has_align",
                            p2(P::Eq, byte_at("s", var("p")), int(44)),
                            case_expr(
                                if_else(
                                    var("has_align"),
                                    let_in(
                                        "ap0",
                                        p2(P::Add, var("p"), int(1)),
                                        let_in(
                                            "neg",
                                            and(
                                                p2(P::Lt, var("ap0"), var("n")),
                                                p2(P::Eq, byte_at("s", var("ap0")), int(45)),
                                            ),
                                            case_expr(
                                                app(
                                                    &parse_uint,
                                                    vec![
                                                        var("s"),
                                                        var("n"),
                                                        if_else(
                                                            var("neg"),
                                                            p2(P::Add, var("ap0"), int(1)),
                                                            var("ap0"),
                                                        ),
                                                        int(0),
                                                        int(0),
                                                    ],
                                                ),
                                                vec![FrontendAlt {
                                                    tag: TAG_TUPLE3,
                                                    ctor_name: "_Tuple3".to_owned(),
                                                    bindings: vec![
                                                        "ap".to_owned(),
                                                        "am".to_owned(),
                                                        "ac".to_owned(),
                                                    ],
                                                    body: if_else(
                                                        p2(P::Eq, var("ac"), int(0)),
                                                        make_con(
                                                            TAG_TUPLE2,
                                                            "_Tuple2",
                                                            vec![int(-1), int(0)],
                                                        ),
                                                        make_con(
                                                            TAG_TUPLE2,
                                                            "_Tuple2",
                                                            vec![
                                                                var("ap"),
                                                                if_else(
                                                                    var("neg"),
                                                                    p2(P::Sub, int(0), var("am")),
                                                                    var("am"),
                                                                ),
                                                            ],
                                                        ),
                                                    ),
                                                }],
                                                None,
                                            ),
                                        ),
                                    ),
                                    make_con(TAG_TUPLE2, "_Tuple2", vec![var("p"), int(0)]),
                                ),
                                vec![FrontendAlt {
                                    tag: TAG_TUPLE2,
                                    ctor_name: "_Tuple2".to_owned(),
                                    bindings: vec!["q".to_owned(), "align".to_owned()],
                                    body: if_else(
                                        or(
                                            p2(P::Lt, var("q"), int(0)),
                                            p2(P::Ge, var("q"), var("n")),
                                        ),
                                        fmt_exn.clone(),
                                        let_in(
                                            "qb",
                                            byte_at("s", var("q")),
                                            let_in(
                                                "close",
                                                if_else(
                                                    p2(P::Eq, var("qb"), int(125)),
                                                    var("q"),
                                                    if_else(
                                                        p2(P::Eq, var("qb"), int(58)),
                                                        app(
                                                            &find_close,
                                                            vec![
                                                                var("s"),
                                                                var("n"),
                                                                p2(P::Add, var("q"), int(1)),
                                                            ],
                                                        ),
                                                        int(-1),
                                                    ),
                                                ),
                                                if_else(
                                                    p2(P::Lt, var("close"), int(0)),
                                                    fmt_exn.clone(),
                                                    let_in(
                                                        "spec",
                                                        if_else(
                                                            p2(P::Eq, var("qb"), int(58)),
                                                            slice(
                                                                "s",
                                                                p2(P::Add, var("q"), int(1)),
                                                                p2(
                                                                    P::Sub,
                                                                    p2(
                                                                        P::Sub,
                                                                        var("close"),
                                                                        var("q"),
                                                                    ),
                                                                    int(1),
                                                                ),
                                                            ),
                                                            str_lit(""),
                                                        ),
                                                        let_in(
                                                            "piece",
                                                            app(
                                                                &align_fn,
                                                                vec![
                                                                    app(
                                                                        &fmt_one,
                                                                        vec![
                                                                            app(
                                                                                &list_nth,
                                                                                vec![
                                                                                    var("items"),
                                                                                    var("idx"),
                                                                                ],
                                                                            ),
                                                                            var("spec"),
                                                                        ],
                                                                    ),
                                                                    var("align"),
                                                                ],
                                                            ),
                                                            app(
                                                                &scan_fn,
                                                                vec![
                                                                    var("s"),
                                                                    var("n"),
                                                                    p2(
                                                                        P::Add,
                                                                        var("close"),
                                                                        int(1),
                                                                    ),
                                                                    var("items"),
                                                                    p2(
                                                                        P::Append,
                                                                        var("acc"),
                                                                        var("piece"),
                                                                    ),
                                                                ],
                                                            ),
                                                        ),
                                                    ),
                                                ),
                                            ),
                                        ),
                                    ),
                                }],
                                None,
                            ),
                        ),
                    ),
                }],
                None,
            );

            ctx.define(
                &scan_fn,
                &["s", "n", "i", "items", "acc"],
                if_else(
                    p2(P::Ge, var("i"), var("n")),
                    var("acc"),
                    let_in(
                        "b",
                        byte_at("s", var("i")),
                        if_else(
                            p2(P::Eq, var("b"), int(123)),
                            if_else(
                                and(
                                    p2(P::Lt, p2(P::Add, var("i"), int(1)), var("n")),
                                    p2(P::Eq, byte_at("s", p2(P::Add, var("i"), int(1))), int(123)),
                                ),
                                app(
                                    &scan_fn,
                                    vec![
                                        var("s"),
                                        var("n"),
                                        p2(P::Add, var("i"), int(2)),
                                        var("items"),
                                        p2(P::Append, var("acc"), str_lit("{")),
                                    ],
                                ),
                                parse_placeholder,
                            ),
                            if_else(
                                p2(P::Eq, var("b"), int(125)),
                                if_else(
                                    and(
                                        p2(P::Lt, p2(P::Add, var("i"), int(1)), var("n")),
                                        p2(
                                            P::Eq,
                                            byte_at("s", p2(P::Add, var("i"), int(1))),
                                            int(125),
                                        ),
                                    ),
                                    app(
                                        &scan_fn,
                                        vec![
                                            var("s"),
                                            var("n"),
                                            p2(P::Add, var("i"), int(2)),
                                            var("items"),
                                            p2(P::Append, var("acc"), str_lit("}")),
                                        ],
                                    ),
                                    fmt_exn.clone(),
                                ),
                                app(
                                    &scan_fn,
                                    vec![
                                        var("s"),
                                        var("n"),
                                        p2(P::Add, var("i"), int(1)),
                                        var("items"),
                                        p2(P::Append, var("acc"), p1(P::CharToStr, var("b"))),
                                    ],
                                ),
                            ),
                        ),
                    ),
                ),
            );

            let body = if_else(
                Self::is_null_str("s"),
                null_exn,
                app(
                    &scan_fn,
                    vec![
                        var("s"),
                        p1(P::StrLen, var("s")),
                        int(0),
                        var("items"),
                        str_lit(""),
                    ],
                ),
            );
            ctx.define(name, &["s", "items"], body);
        })
    }

    /// Format `fmt_expr` with already-lowered argument expressions (supports arbitrary arity).
    pub(super) fn format_composite_parts(
        &mut self,
        fmt_expr: FrontendExpr,
        items: Vec<(FrontendExpr, Option<Ty>)>,
    ) -> Result<TypedExpr, String> {
        let helper = self.string_format_runtime();
        let (exprs, tys): (Vec<FrontendExpr>, Vec<Ty>) = items
            .into_iter()
            .map(|(e, t)| (e, t.unwrap_or_else(|| Ty::con(STRING))))
            .unzip();
        let list = self.build_format_items(exprs, &tys)?;
        Ok(TypedExpr::string(app(helper, vec![fmt_expr, list])).of_type(&Ty::con(STRING)))
    }

    /// Format a tuple `(format, arg0[, arg1[, ...]])` into a `FrontendExpr` producing `string`.
    fn format_composite_arg(&mut self, arg: &TypedExpr) -> Result<Option<FrontendExpr>, String> {
        let helper = self.string_format_runtime();
        let parts = arg.ty.as_ref().and_then(tuple_items).unwrap_or_default();
        let part_tys: Vec<Ty> = parts.into_iter().cloned().collect();
        match (&arg.expr, part_tys.len()) {
            (
                FrontendExpr::MakeCon {
                    ctor_name, fields, ..
                },
                _,
            ) if ctor_name.starts_with("_Tuple") && fields.len() >= 2 => {
                let fmt_expr = fields[0].clone();
                let item_tys = if part_tys.len() == fields.len() {
                    &part_tys[1..]
                } else {
                    &[]
                };
                let items = self.build_format_items(fields[1..].to_vec(), item_tys)?;
                Ok(Some(app(helper, vec![fmt_expr, items])))
            }
            (_, n @ 2..=4) => {
                let (tag, ctor) = match n {
                    2 => (TAG_TUPLE2, "_Tuple2"),
                    3 => (TAG_TUPLE3, "_Tuple3"),
                    _ => (TAG_TUPLE4, "_Tuple4"),
                };
                let binds: Vec<String> = (0..n)
                    .map(|i| self.fresh.fresh(&format!("_sf{i}")))
                    .collect();
                let fmt_var = var(&binds[0]);
                let item_vars: Vec<FrontendExpr> = binds[1..].iter().map(var).collect();
                let items = self.build_format_items(item_vars, &part_tys[1..])?;
                Ok(Some(case_expr(
                    arg.expr.clone(),
                    vec![FrontendAlt {
                        tag,
                        ctor_name: ctor.to_owned(),
                        bindings: binds,
                        body: app(helper, vec![fmt_var, items]),
                    }],
                    None,
                )))
            }
            _ => Ok(None),
        }
    }

    /// `System.String.Format(format, arg0[, arg1[, arg2]])`.
    pub(super) fn string_format(
        &mut self,
        node: &CstNode,
        args: Vec<TypedExpr>,
    ) -> Result<TypedExpr, String> {
        let [arg] = args.as_slice() else {
            return Err(error_at(node, "unsupported call of `String.Format`"));
        };
        let Some(expr) = self.format_composite_arg(arg)? else {
            return Err(error_at(node, "unsupported call of `String.Format`"));
        };
        Ok(TypedExpr::string(expr).of_type(&Ty::con(STRING)))
    }

    /// `sb.AppendFormat(format, arg0[, arg1[, arg2]])`.
    pub(super) fn string_builder_append_format(
        &mut self,
        node: &CstNode,
        recv: TypedExpr,
        arg: TypedExpr,
    ) -> Result<TypedExpr, String> {
        let Some(piece) = self.format_composite_arg(&arg)? else {
            return Err(error_at(
                node,
                "unsupported call of `StringBuilder.AppendFormat`",
            ));
        };
        let rv = self.fresh.fresh("_sb");
        let ignored = self.fresh.fresh("_sbf");
        let next = p2(P::Append, p1(P::RefGet, var(&rv)), piece);
        let body = let_in(ignored, p2(P::RefSet, var(&rv), next), var(&rv));
        Ok(TypedExpr::scalar(let_in(rv, recv.expr, body)).of_type(&Ty::con(STRING_BUILDER)))
    }
}
