//! `System.Globalization.CultureInfo.InvariantCulture` and 3-argument
//! `<Number>.TryParse(s, NumberStyles, IFormatProvider)`.

use super::{LowerCtx, TAG_CULTURE_INFO, TAG_TUPLE2, TAG_TUPLE3, TAG_TUPLE4, TypedExpr, case_expr};
use crate::typeck::{BOOL, CULTURE_INFO, FLOAT32, INT, STRING, tuple};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp as P};
use mimoid_lang_common::ir::{
    app, bool_lit, float_lit, if_else, int, let_in, make_con, p1, p2, prim, str_lit, var,
};
use mimoid_lang_common::types::Ty;

const ALLOW_LEADING_WHITE: i64 = 1;
const ALLOW_TRAILING_WHITE: i64 = 2;
const ALLOW_LEADING_SIGN: i64 = 4;
const ALLOW_TRAILING_SIGN: i64 = 8;
const ALLOW_PARENTHESES: i64 = 16;
const ALLOW_DECIMAL_POINT: i64 = 32;
const ALLOW_THOUSANDS: i64 = 64;
const ALLOW_EXPONENT: i64 = 128;
const ALLOW_HEX_SPECIFIER: i64 = 512;
const ALLOW_BINARY_SPECIFIER: i64 = 1024;

const LIMIT_32: i64 = 1_i64 << 32;

fn has_flag(style: &str, flag: i64) -> FrontendExpr {
    p2(P::Ne, p2(P::BitAnd, var(style), int(flag)), int(0))
}

fn and(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    if_else(a, b, bool_lit(false))
}

fn or(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    if_else(a, bool_lit(true), b)
}

fn in_range(bv: &str, lo: i64, hi: i64) -> FrontendExpr {
    and(p2(P::Ge, var(bv), int(lo)), p2(P::Le, var(bv), int(hi)))
}

fn is_digit(bv: &str) -> FrontendExpr {
    in_range(bv, 48, 57)
}

fn byte_at(s: &str, idx: FrontendExpr) -> FrontendExpr {
    p2(P::StrByteAt, var(s), idx)
}

fn slice(s: &str, start: FrontendExpr, len: FrontendExpr) -> FrontendExpr {
    prim(P::StrSlice, vec![var(s), start, len])
}

impl LowerCtx {
    /// `System.Globalization.CultureInfo.InvariantCulture`.
    pub(super) fn invariant_culture_expr(&self) -> TypedExpr {
        TypedExpr::scalar(make_con(TAG_CULTURE_INFO, "_CultureInfo", Vec::new()))
            .of_type(&Ty::con(CULTURE_INFO))
    }

    /// Property access on a `System.Globalization.CultureInfo` value.
    pub(super) fn culture_info_prop(&mut self, recv: TypedExpr, prop: &str) -> Option<TypedExpr> {
        let (expr, ty) = match prop {
            "Name" => (str_lit(""), STRING),
            "DisplayName" | "EnglishName" | "NativeName" => {
                (str_lit("Invariant Language (Invariant Country)"), STRING)
            }
            "TwoLetterISOLanguageName" => (str_lit("iv"), STRING),
            "ThreeLetterISOLanguageName" => (str_lit("IVL"), STRING),
            "LCID" => (int(127), INT),
            "IsReadOnly" => (bool_lit(true), BOOL),
            _ => return None,
        };
        let rv = self.fresh.fresh("_ci");
        Some(TypedExpr::scalar(let_in(rv, recv.expr, expr)).of_type(&Ty::con(ty)))
    }

    /// `ci.ToString()`.
    pub(super) fn culture_info_to_string(&mut self, recv: TypedExpr) -> TypedExpr {
        let rv = self.fresh.fresh("_ci");
        TypedExpr::string(let_in(rv, recv.expr, str_lit(""))).of_type(&Ty::con(STRING))
    }

    /// Helper that trims leading/trailing ASCII whitespace according to `NumberStyles` flags.
    fn styled_trim_helper(&mut self) -> String {
        self.runtime("styled_trim", |ctx, name| {
            let lead = format!("{name}__lead");
            let trail = format!("{name}__trail");
            ctx.define(
                &lead,
                &["s", "n", "i"],
                if_else(
                    p2(P::Ge, var("i"), var("n")),
                    var("n"),
                    let_in(
                        "b",
                        byte_at("s", var("i")),
                        if_else(
                            Self::is_ascii_ws("b"),
                            app(
                                &lead,
                                vec![var("s"), var("n"), p2(P::Add, var("i"), int(1))],
                            ),
                            var("i"),
                        ),
                    ),
                ),
            );
            ctx.define(
                &trail,
                &["s", "lo", "j"],
                if_else(
                    p2(P::Le, var("j"), var("lo")),
                    var("lo"),
                    let_in(
                        "b",
                        byte_at("s", p2(P::Sub, var("j"), int(1))),
                        if_else(
                            Self::is_ascii_ws("b"),
                            app(
                                &trail,
                                vec![var("s"), var("lo"), p2(P::Sub, var("j"), int(1))],
                            ),
                            var("j"),
                        ),
                    ),
                ),
            );
            let body = let_in(
                "n",
                p1(P::StrLen, var("s")),
                let_in(
                    "lo",
                    if_else(
                        has_flag("st", ALLOW_LEADING_WHITE),
                        app(&lead, vec![var("s"), var("n"), int(0)]),
                        int(0),
                    ),
                    let_in(
                        "hi",
                        if_else(
                            has_flag("st", ALLOW_TRAILING_WHITE),
                            app(&trail, vec![var("s"), var("lo"), var("n")]),
                            var("n"),
                        ),
                        slice("s", var("lo"), p2(P::Sub, var("hi"), var("lo"))),
                    ),
                ),
            );
            ctx.define(name, &["s", "st"], body);
        })
    }

    /// Helper that parses leading parens / leading sign / trailing sign for styled `TryParse`.
    /// Returns `_Tuple3(neg: bool, start: int, stop: int)` or `stop = -1` if invalid.
    fn styled_sign_helper(&mut self) -> String {
        self.runtime("styled_sign", |ctx, name| {
            let ret = |neg: bool, start: FrontendExpr, stop: FrontendExpr| {
                make_con(TAG_TUPLE3, "_Tuple3", vec![bool_lit(neg), start, stop])
            };
            let b_first = byte_at("t", int(0));
            let b_last = byte_at("t", p2(P::Sub, var("n"), int(1)));
            let is_parens = and(
                has_flag("st", ALLOW_PARENTHESES),
                and(
                    p2(P::Ge, var("n"), int(2)),
                    and(
                        p2(P::Eq, b_first.clone(), int(40)),
                        p2(P::Eq, b_last.clone(), int(41)),
                    ),
                ),
            );
            let is_lead_neg = and(
                has_flag("st", ALLOW_LEADING_SIGN),
                p2(P::Eq, b_first.clone(), int(45)),
            );
            let is_lead_pos = and(
                has_flag("st", ALLOW_LEADING_SIGN),
                p2(P::Eq, b_first, int(43)),
            );
            let is_trail_neg = and(
                has_flag("st", ALLOW_TRAILING_SIGN),
                p2(P::Eq, b_last.clone(), int(45)),
            );
            let is_trail_pos = and(
                has_flag("st", ALLOW_TRAILING_SIGN),
                p2(P::Eq, b_last, int(43)),
            );
            let body = if_else(
                is_parens,
                ret(true, int(1), p2(P::Sub, var("n"), int(1))),
                if_else(
                    is_lead_neg,
                    ret(true, int(1), var("n")),
                    if_else(
                        is_lead_pos,
                        ret(false, int(1), var("n")),
                        if_else(
                            is_trail_neg,
                            ret(true, int(0), p2(P::Sub, var("n"), int(1))),
                            if_else(
                                is_trail_pos,
                                ret(false, int(0), p2(P::Sub, var("n"), int(1))),
                                ret(false, int(0), var("n")),
                            ),
                        ),
                    ),
                ),
            );
            ctx.define(name, &["t", "n", "st"], body);
        })
    }

    /// Dispatch `<Primitive>.TryParse(s, style, provider)` returning `(bool * <target>)`.
    /// `provider` is evaluated for side effects; Mimoid uses invariant culture rules
    /// (`.` decimal, `,` group separator, `+`/`-` signs), matching `CultureInfo.InvariantCulture`.
    pub(super) fn try_parse_styled_expr(
        &mut self,
        target: &'static str,
        s: FrontendExpr,
        style: FrontendExpr,
        provider: FrontendExpr,
    ) -> TypedExpr {
        let pv = self.fresh.fresh("_tpp");
        let inner = match target {
            "float" | FLOAT32 => self.float_try_parse_styled(target, s, style),
            _ => self.int_try_parse_styled(target, s, style),
        };
        let ret_ty = tuple(vec![Ty::con(BOOL), Ty::con(target)]);
        TypedExpr::scalar(let_in(pv, provider, inner)).of_type(&ret_ty)
    }

    /// `<IntType>.TryParse(s, NumberStyles, IFormatProvider)`.
    fn int_try_parse_styled(
        &mut self,
        target: &'static str,
        s: FrontendExpr,
        style: FrontendExpr,
    ) -> FrontendExpr {
        let (bits, signed): (u32, bool) = match target {
            "sbyte" => (8, true),
            "byte" => (8, false),
            "int16" => (16, true),
            "uint16" => (16, false),
            INT => (32, true),
            "uint32" => (32, false),
            "int64" => (64, true),
            "uint64" => (64, false),
            _ => unreachable!("unexpected integer TryParse target: {target}"),
        };
        let trim_fn = self.styled_trim_helper();
        let sign_fn = self.styled_sign_helper();
        let key = format!("int_try_parse_styled_{target}");
        let helper = self.runtime(&key, |ctx, name| {
            let scan_rad = format!("{name}__rad");
            let scan_dec = format!("{name}__dec");
            let scan_zeros = format!("{name}__zeros");
            let scan_exp = format!("{name}__exp");
            let mul10_pow = format!("{name}__p10");
            let fail = || make_con(TAG_TUPLE2, "_Tuple2", vec![bool_lit(false), int(0)]);
            let ok = |v: FrontendExpr| make_con(TAG_TUPLE2, "_Tuple2", vec![bool_lit(true), v]);

            // Scan base-`rad` (2 or 16) digits into `(hi, lo)` with `hi == LIMIT_32` on overflow.
            // Returns `_Tuple3(end_idx, hi, lo)`.
            let rad_digit = let_in(
                "d",
                if_else(
                    is_digit("b"),
                    p2(P::Sub, var("b"), int(48)),
                    if_else(
                        in_range("b", 65, 70),
                        p2(P::Sub, var("b"), int(55)),
                        if_else(
                            in_range("b", 97, 102),
                            p2(P::Sub, var("b"), int(87)),
                            int(-1),
                        ),
                    ),
                ),
                if_else(
                    and(p2(P::Ge, var("d"), int(0)), p2(P::Lt, var("d"), var("rad"))),
                    let_in(
                        "l",
                        p2(P::Add, p2(P::Mul, var("lo"), var("rad")), var("d")),
                        let_in(
                            "h",
                            p2(
                                P::Add,
                                p2(P::Mul, var("hi"), var("rad")),
                                p2(P::Div, var("l"), int(LIMIT_32)),
                            ),
                            let_in(
                                "nh",
                                if_else(
                                    p2(P::Ge, var("h"), int(LIMIT_32)),
                                    int(LIMIT_32),
                                    var("h"),
                                ),
                                app(
                                    &scan_rad,
                                    vec![
                                        var("t"),
                                        var("n"),
                                        p2(P::Add, var("i"), int(1)),
                                        var("rad"),
                                        var("nh"),
                                        p2(P::Mod, var("l"), int(LIMIT_32)),
                                    ],
                                ),
                            ),
                        ),
                    ),
                    make_con(TAG_TUPLE3, "_Tuple3", vec![var("i"), var("hi"), var("lo")]),
                ),
            );
            ctx.define(
                &scan_rad,
                &["t", "n", "i", "rad", "hi", "lo"],
                if_else(
                    p2(P::Ge, var("i"), var("n")),
                    make_con(TAG_TUPLE3, "_Tuple3", vec![var("i"), var("hi"), var("lo")]),
                    let_in("b", byte_at("t", var("i")), rad_digit),
                ),
            );

            // Scan decimal digits, skipping `,` when `allow_th` is true.
            // Returns `_Tuple3(end_idx, hi, lo)` where `has` is checked by separate count.
            ctx.define(
                &scan_dec,
                &["t", "stop", "i", "allow_th", "hi", "lo", "digits"],
                if_else(
                    p2(P::Ge, var("i"), var("stop")),
                    make_con(
                        TAG_TUPLE4,
                        "_Tuple4",
                        vec![var("i"), var("hi"), var("lo"), var("digits")],
                    ),
                    let_in(
                        "b",
                        byte_at("t", var("i")),
                        if_else(
                            is_digit("b"),
                            let_in(
                                "d",
                                p2(P::Sub, var("b"), int(48)),
                                let_in(
                                    "l",
                                    p2(P::Add, p2(P::Mul, var("lo"), int(10)), var("d")),
                                    let_in(
                                        "h",
                                        p2(
                                            P::Add,
                                            p2(P::Mul, var("hi"), int(10)),
                                            p2(P::Div, var("l"), int(LIMIT_32)),
                                        ),
                                        let_in(
                                            "nh",
                                            if_else(
                                                p2(P::Ge, var("h"), int(LIMIT_32)),
                                                int(LIMIT_32),
                                                var("h"),
                                            ),
                                            app(
                                                &scan_dec,
                                                vec![
                                                    var("t"),
                                                    var("stop"),
                                                    p2(P::Add, var("i"), int(1)),
                                                    var("allow_th"),
                                                    var("nh"),
                                                    p2(P::Mod, var("l"), int(LIMIT_32)),
                                                    p2(P::Add, var("digits"), int(1)),
                                                ],
                                            ),
                                        ),
                                    ),
                                ),
                            ),
                            if_else(
                                and(
                                    var("allow_th"),
                                    and(
                                        p2(P::Eq, var("b"), int(44)),
                                        p2(P::Gt, var("digits"), int(0)),
                                    ),
                                ),
                                app(
                                    &scan_dec,
                                    vec![
                                        var("t"),
                                        var("stop"),
                                        p2(P::Add, var("i"), int(1)),
                                        var("allow_th"),
                                        var("hi"),
                                        var("lo"),
                                        var("digits"),
                                    ],
                                ),
                                make_con(
                                    TAG_TUPLE4,
                                    "_Tuple4",
                                    vec![var("i"), var("hi"), var("lo"), var("digits")],
                                ),
                            ),
                        ),
                    ),
                ),
            );

            // Scan fractional `'0'` digits; returns end index or `-1` if a non-zero digit appears.
            ctx.define(
                &scan_zeros,
                &["t", "stop", "i"],
                if_else(
                    p2(P::Ge, var("i"), var("stop")),
                    var("i"),
                    let_in(
                        "b",
                        byte_at("t", var("i")),
                        if_else(
                            p2(P::Eq, var("b"), int(48)),
                            app(
                                &scan_zeros,
                                vec![var("t"), var("stop"), p2(P::Add, var("i"), int(1))],
                            ),
                            if_else(is_digit("b"), int(-1), var("i")),
                        ),
                    ),
                ),
            );

            // Scan exponent magnitude (capped at 1000); returns `_Tuple2(end, exp)`.
            ctx.define(
                &scan_exp,
                &["t", "stop", "i", "acc", "cnt"],
                if_else(
                    p2(P::Ge, var("i"), var("stop")),
                    if_else(
                        p2(P::Gt, var("cnt"), int(0)),
                        make_con(TAG_TUPLE2, "_Tuple2", vec![var("i"), var("acc")]),
                        make_con(TAG_TUPLE2, "_Tuple2", vec![int(-1), int(0)]),
                    ),
                    let_in(
                        "b",
                        byte_at("t", var("i")),
                        if_else(
                            is_digit("b"),
                            let_in(
                                "na",
                                p2(
                                    P::Add,
                                    p2(P::Mul, var("acc"), int(10)),
                                    p2(P::Sub, var("b"), int(48)),
                                ),
                                app(
                                    &scan_exp,
                                    vec![
                                        var("t"),
                                        var("stop"),
                                        p2(P::Add, var("i"), int(1)),
                                        if_else(
                                            p2(P::Gt, var("na"), int(1000)),
                                            int(1000),
                                            var("na"),
                                        ),
                                        p2(P::Add, var("cnt"), int(1)),
                                    ],
                                ),
                            ),
                            if_else(
                                p2(P::Gt, var("cnt"), int(0)),
                                make_con(TAG_TUPLE2, "_Tuple2", vec![var("i"), var("acc")]),
                                make_con(TAG_TUPLE2, "_Tuple2", vec![int(-1), int(0)]),
                            ),
                        ),
                    ),
                ),
            );

            // Multiply `(hi, lo)` by `10^exp` (overflow sentinel `hi == LIMIT_32`).
            ctx.define(
                &mul10_pow,
                &["hi", "lo", "exp"],
                if_else(
                    or(
                        p2(P::Le, var("exp"), int(0)),
                        or(
                            p2(P::Ge, var("hi"), int(LIMIT_32)),
                            and(p2(P::Eq, var("hi"), int(0)), p2(P::Eq, var("lo"), int(0))),
                        ),
                    ),
                    make_con(TAG_TUPLE2, "_Tuple2", vec![var("hi"), var("lo")]),
                    let_in(
                        "l",
                        p2(P::Mul, var("lo"), int(10)),
                        let_in(
                            "h",
                            p2(
                                P::Add,
                                p2(P::Mul, var("hi"), int(10)),
                                p2(P::Div, var("l"), int(LIMIT_32)),
                            ),
                            app(
                                &mul10_pow,
                                vec![
                                    if_else(
                                        p2(P::Ge, var("h"), int(LIMIT_32)),
                                        int(LIMIT_32),
                                        var("h"),
                                    ),
                                    p2(P::Mod, var("l"), int(LIMIT_32)),
                                    p2(P::Sub, var("exp"), int(1)),
                                ],
                            ),
                        ),
                    ),
                ),
            );

            let bits_val = || p2(P::Add, p2(P::Mul, var("hi"), int(LIMIT_32)), var("lo"));

            let rad_checked = if bits == 64 {
                if_else(p2(P::Lt, var("hi"), int(LIMIT_32)), ok(bits_val()), fail())
            } else {
                let width_limit: i64 = 1_i64 << bits;
                let sign_bit: i64 = 1_i64 << (bits - 1);
                let val = if signed {
                    if_else(
                        p2(P::Ge, var("lo"), int(sign_bit)),
                        p2(P::Sub, var("lo"), int(width_limit)),
                        var("lo"),
                    )
                } else {
                    var("lo")
                };
                if_else(
                    and(
                        p2(P::Eq, var("hi"), int(0)),
                        p2(P::Lt, var("lo"), int(width_limit)),
                    ),
                    ok(val),
                    fail(),
                )
            };

            let parse_radix = |rad: i64| {
                case_expr(
                    app(
                        &scan_rad,
                        vec![var("t"), var("n"), int(0), int(rad), int(0), int(0)],
                    ),
                    vec![FrontendAlt {
                        tag: TAG_TUPLE3,
                        ctor_name: "_Tuple3".to_owned(),
                        bindings: vec!["last".to_owned(), "hi".to_owned(), "lo".to_owned()],
                        body: if_else(
                            or(
                                p2(P::Eq, var("last"), int(0)),
                                p2(P::Ne, var("last"), var("n")),
                            ),
                            fail(),
                            rad_checked.clone(),
                        ),
                    }],
                    None,
                )
            };

            let dec_checked = if signed {
                let (max_pos, max_neg): (i64, i64) = match bits {
                    8 => (i64::from(i8::MAX), 128),
                    16 => (i64::from(i16::MAX), 32_768),
                    32 => (i64::from(i32::MAX), 2_147_483_648),
                    _ => (0, 0),
                };
                if bits == 64 {
                    let half: i64 = 1_i64 << 31;
                    if_else(
                        var("neg"),
                        if_else(
                            or(
                                p2(P::Lt, var("hi"), int(half)),
                                and(
                                    p2(P::Eq, var("hi"), int(half)),
                                    p2(P::Eq, var("lo"), int(0)),
                                ),
                            ),
                            ok(p2(P::Sub, int(0), bits_val())),
                            fail(),
                        ),
                        if_else(p2(P::Lt, var("hi"), int(half)), ok(bits_val()), fail()),
                    )
                } else {
                    if_else(
                        var("neg"),
                        if_else(
                            and(
                                p2(P::Eq, var("hi"), int(0)),
                                p2(P::Le, var("lo"), int(max_neg)),
                            ),
                            ok(p2(P::Sub, int(0), var("lo"))),
                            fail(),
                        ),
                        if_else(
                            and(
                                p2(P::Eq, var("hi"), int(0)),
                                p2(P::Le, var("lo"), int(max_pos)),
                            ),
                            ok(var("lo")),
                            fail(),
                        ),
                    )
                }
            } else if bits == 64 {
                if_else(
                    var("neg"),
                    if_else(
                        and(p2(P::Eq, var("hi"), int(0)), p2(P::Eq, var("lo"), int(0))),
                        ok(int(0)),
                        fail(),
                    ),
                    if_else(p2(P::Lt, var("hi"), int(LIMIT_32)), ok(bits_val()), fail()),
                )
            } else {
                let max_pos: i64 = (1_i64 << bits) - 1;
                if_else(
                    var("neg"),
                    if_else(
                        and(p2(P::Eq, var("hi"), int(0)), p2(P::Eq, var("lo"), int(0))),
                        ok(int(0)),
                        fail(),
                    ),
                    if_else(
                        and(
                            p2(P::Eq, var("hi"), int(0)),
                            p2(P::Le, var("lo"), int(max_pos)),
                        ),
                        ok(var("lo")),
                        fail(),
                    ),
                )
            };

            let after_exp = case_expr(
                app(&mul10_pow, vec![var("hi0"), var("lo0"), var("exp_val")]),
                vec![FrontendAlt {
                    tag: TAG_TUPLE2,
                    ctor_name: "_Tuple2".to_owned(),
                    bindings: vec!["hi".to_owned(), "lo".to_owned()],
                    body: dec_checked.clone(),
                }],
                None,
            );
            let check_exp = if_else(
                and(
                    has_flag("st", ALLOW_EXPONENT),
                    and(
                        p2(P::Lt, var("after_dot"), var("stop")),
                        or(
                            p2(P::Eq, byte_at("t", var("after_dot")), int(101)),
                            p2(P::Eq, byte_at("t", var("after_dot")), int(69)),
                        ),
                    ),
                ),
                let_in(
                    "ec1",
                    if_else(
                        p2(P::Lt, p2(P::Add, var("after_dot"), int(1)), var("stop")),
                        byte_at("t", p2(P::Add, var("after_dot"), int(1))),
                        int(0),
                    ),
                    let_in(
                        "exp_neg",
                        p2(P::Eq, var("ec1"), int(45)),
                        let_in(
                            "es",
                            if_else(
                                or(var("exp_neg"), p2(P::Eq, var("ec1"), int(43))),
                                p2(P::Add, var("after_dot"), int(2)),
                                p2(P::Add, var("after_dot"), int(1)),
                            ),
                            case_expr(
                                app(
                                    &scan_exp,
                                    vec![var("t"), var("stop"), var("es"), int(0), int(0)],
                                ),
                                vec![FrontendAlt {
                                    tag: TAG_TUPLE2,
                                    ctor_name: "_Tuple2".to_owned(),
                                    bindings: vec!["eend".to_owned(), "exp_val".to_owned()],
                                    body: if_else(
                                        p2(P::Ne, var("eend"), var("stop")),
                                        fail(),
                                        if_else(
                                            var("exp_neg"),
                                            if_else(
                                                and(
                                                    p2(P::Eq, var("hi0"), int(0)),
                                                    p2(P::Eq, var("lo0"), int(0)),
                                                ),
                                                ok(int(0)),
                                                fail(),
                                            ),
                                            after_exp,
                                        ),
                                    ),
                                }],
                                None,
                            ),
                        ),
                    ),
                ),
                if_else(
                    p2(P::Ne, var("after_dot"), var("stop")),
                    fail(),
                    let_in("hi", var("hi0"), let_in("lo", var("lo0"), dec_checked)),
                ),
            );

            let parse_dec = case_expr(
                app(&sign_fn, vec![var("t"), var("n"), var("st")]),
                vec![FrontendAlt {
                    tag: TAG_TUPLE3,
                    ctor_name: "_Tuple3".to_owned(),
                    bindings: vec!["neg".to_owned(), "start".to_owned(), "stop".to_owned()],
                    body: if_else(
                        p2(P::Ge, var("start"), var("stop")),
                        fail(),
                        case_expr(
                            app(
                                &scan_dec,
                                vec![
                                    var("t"),
                                    var("stop"),
                                    var("start"),
                                    has_flag("st", ALLOW_THOUSANDS),
                                    int(0),
                                    int(0),
                                    int(0),
                                ],
                            ),
                            vec![FrontendAlt {
                                tag: TAG_TUPLE4,
                                ctor_name: "_Tuple4".to_owned(),
                                bindings: vec![
                                    "last".to_owned(),
                                    "hi0".to_owned(),
                                    "lo0".to_owned(),
                                    "digits".to_owned(),
                                ],
                                body: if_else(
                                    p2(P::Eq, var("digits"), int(0)),
                                    fail(),
                                    let_in(
                                        "after_dot",
                                        if_else(
                                            and(
                                                has_flag("st", ALLOW_DECIMAL_POINT),
                                                and(
                                                    p2(P::Lt, var("last"), var("stop")),
                                                    p2(P::Eq, byte_at("t", var("last")), int(46)),
                                                ),
                                            ),
                                            app(
                                                &scan_zeros,
                                                vec![
                                                    var("t"),
                                                    var("stop"),
                                                    p2(P::Add, var("last"), int(1)),
                                                ],
                                            ),
                                            var("last"),
                                        ),
                                        if_else(
                                            p2(P::Lt, var("after_dot"), int(0)),
                                            fail(),
                                            check_exp,
                                        ),
                                    ),
                                ),
                            }],
                            None,
                        ),
                    ),
                }],
                None,
            );

            let body = if_else(
                Self::is_null_str("s"),
                fail(),
                let_in(
                    "t",
                    app(&trim_fn, vec![var("s"), var("st")]),
                    let_in(
                        "n",
                        p1(P::StrLen, var("t")),
                        if_else(
                            p2(P::Eq, var("n"), int(0)),
                            fail(),
                            if_else(
                                has_flag("st", ALLOW_HEX_SPECIFIER),
                                parse_radix(16),
                                if_else(
                                    has_flag("st", ALLOW_BINARY_SPECIFIER),
                                    parse_radix(2),
                                    parse_dec,
                                ),
                            ),
                        ),
                    ),
                ),
            );
            ctx.define(name, &["s", "st"], body);
        });
        app(helper, vec![s, style])
    }

    /// `Double.TryParse(s, NumberStyles, IFormatProvider)` / `Single.TryParse(...)`.
    fn float_try_parse_styled(
        &mut self,
        target: &'static str,
        s: FrontendExpr,
        style: FrontendExpr,
    ) -> FrontendExpr {
        let trim_fn = self.styled_trim_helper();
        let sign_fn = self.styled_sign_helper();
        let eq_ci = self.string_equals_ignore_case();
        let read_num = self.number_reader();
        let is_single = target == FLOAT32;
        let single_fn = is_single.then(|| self.round_to_single(var("val")));
        let key = if is_single {
            "single_try_parse_styled"
        } else {
            "double_try_parse_styled"
        };
        let helper = self.runtime(key, |ctx, name| {
            let scan_digits = format!("{name}__digits");
            let fail = || {
                make_con(
                    TAG_TUPLE2,
                    "_Tuple2",
                    vec![bool_lit(false), float_lit(0.0)],
                )
            };
            let decode = |norm: FrontendExpr| {
                case_expr(
                    app(&read_num, vec![norm]),
                    vec![FrontendAlt {
                        tag: TAG_TUPLE2,
                        ctor_name: "_Tuple2".to_owned(),
                        bindings: vec!["_fk".to_owned(), "val".to_owned()],
                        body: make_con(
                            TAG_TUPLE2,
                            "_Tuple2",
                            vec![
                                bool_lit(true),
                                single_fn.clone().unwrap_or_else(|| var("val")),
                            ],
                        ),
                    }],
                    None,
                )
            };
            // Scan digits (optionally skipping `,`); returns `_Tuple3(end_idx, digits_count, cleaned_str)`.
            ctx.define(
                &scan_digits,
                &["t", "stop", "i", "allow_th", "cnt", "acc"],
                if_else(
                    p2(P::Ge, var("i"), var("stop")),
                    make_con(
                        TAG_TUPLE3,
                        "_Tuple3",
                        vec![var("i"), var("cnt"), var("acc")],
                    ),
                    let_in(
                        "b",
                        byte_at("t", var("i")),
                        if_else(
                            is_digit("b"),
                            app(
                                &scan_digits,
                                vec![
                                    var("t"),
                                    var("stop"),
                                    p2(P::Add, var("i"), int(1)),
                                    var("allow_th"),
                                    p2(P::Add, var("cnt"), int(1)),
                                    p2(P::Append, var("acc"), p1(P::CharToStr, var("b"))),
                                ],
                            ),
                            if_else(
                                and(
                                    var("allow_th"),
                                    and(p2(P::Eq, var("b"), int(44)), p2(P::Gt, var("cnt"), int(0))),
                                ),
                                app(
                                    &scan_digits,
                                    vec![
                                        var("t"),
                                        var("stop"),
                                        p2(P::Add, var("i"), int(1)),
                                        var("allow_th"),
                                        var("cnt"),
                                        var("acc"),
                                    ],
                                ),
                                make_con(
                                    TAG_TUPLE3,
                                    "_Tuple3",
                                    vec![var("i"), var("cnt"), var("acc")],
                                ),
                            ),
                        ),
                    ),
                ),
            );

            let at_stop = |idx: FrontendExpr| {
                if_else(
                    p2(P::Lt, idx.clone(), var("stop")),
                    byte_at("t", idx),
                    int(0),
                )
            };

            let numeric = case_expr(
                app(&sign_fn, vec![var("t"), var("n"), var("st")]),
                vec![FrontendAlt {
                    tag: TAG_TUPLE3,
                    ctor_name: "_Tuple3".to_owned(),
                    bindings: vec!["neg".to_owned(), "start".to_owned(), "stop".to_owned()],
                    body: if_else(
                        p2(P::Ge, var("start"), var("stop")),
                        fail(),
                        case_expr(
                            app(
                                &scan_digits,
                                vec![
                                    var("t"),
                                    var("stop"),
                                    var("start"),
                                    has_flag("st", ALLOW_THOUSANDS),
                                    int(0),
                                    str_lit(""),
                                ],
                            ),
                            vec![FrontendAlt {
                                tag: TAG_TUPLE3,
                                ctor_name: "_Tuple3".to_owned(),
                                bindings: vec![
                                    "point".to_owned(),
                                    "wcnt".to_owned(),
                                    "wstr".to_owned(),
                                ],
                                body: let_in(
                                    "has_dot",
                                    and(
                                        has_flag("st", ALLOW_DECIMAL_POINT),
                                        p2(P::Eq, at_stop(var("point")), int(46)),
                                    ),
                                    case_expr(
                                        if_else(
                                            var("has_dot"),
                                            app(
                                                &scan_digits,
                                                vec![
                                                    var("t"),
                                                    var("stop"),
                                                    p2(P::Add, var("point"), int(1)),
                                                    bool_lit(false),
                                                    int(0),
                                                    str_lit(""),
                                                ],
                                            ),
                                            make_con(
                                                TAG_TUPLE3,
                                                "_Tuple3",
                                                vec![var("point"), int(0), str_lit("")],
                                            ),
                                        ),
                                        vec![FrontendAlt {
                                            tag: TAG_TUPLE3,
                                            ctor_name: "_Tuple3".to_owned(),
                                            bindings: vec![
                                                "frac_end".to_owned(),
                                                "fcnt".to_owned(),
                                                "fstr".to_owned(),
                                            ],
                                            body: let_in(
                                                "ec",
                                                at_stop(var("frac_end")),
                                                let_in(
                                                    "is_e",
                                                    and(
                                                        has_flag("st", ALLOW_EXPONENT),
                                                        or(
                                                            p2(P::Eq, var("ec"), int(101)),
                                                            p2(P::Eq, var("ec"), int(69)),
                                                        ),
                                                    ),
                                                    let_in(
                                                        "ec1",
                                                        at_stop(p2(P::Add, var("frac_end"), int(1))),
                                                        let_in(
                                                            "exp_has_sign",
                                                            and(
                                                                var("is_e"),
                                                                or(
                                                                    p2(P::Eq, var("ec1"), int(43)),
                                                                    p2(P::Eq, var("ec1"), int(45)),
                                                                ),
                                                            ),
                                                            let_in(
                                                                "exp_start",
                                                                if_else(
                                                                    var("exp_has_sign"),
                                                                    p2(
                                                                        P::Add,
                                                                        var("frac_end"),
                                                                        int(2),
                                                                    ),
                                                                    p2(
                                                                        P::Add,
                                                                        var("frac_end"),
                                                                        int(1),
                                                                    ),
                                                                ),
                                                                case_expr(
                                                                    if_else(
                                                                        var("is_e"),
                                                                        app(
                                                                            &scan_digits,
                                                                            vec![
                                                                                var("t"),
                                                                                var("stop"),
                                                                                var("exp_start"),
                                                                                bool_lit(false),
                                                                                int(0),
                                                                                str_lit(""),
                                                                            ],
                                                                        ),
                                                                        make_con(
                                                                            TAG_TUPLE3,
                                                                            "_Tuple3",
                                                                            vec![
                                                                                var("frac_end"),
                                                                                int(0),
                                                                                str_lit(""),
                                                                            ],
                                                                        ),
                                                                    ),
                                                                    vec![FrontendAlt {
                                                                        tag: TAG_TUPLE3,
                                                                        ctor_name: "_Tuple3"
                                                                            .to_owned(),
                                                                        bindings: vec![
                                                                            "exp_end".to_owned(),
                                                                            "ecnt".to_owned(),
                                                                            "estr".to_owned(),
                                                                        ],
                                                                        body: if_else(
                                                                            and(
                                                                                p2(
                                                                                    P::Gt,
                                                                                    p2(
                                                                                        P::Add,
                                                                                        var("wcnt"),
                                                                                        var("fcnt"),
                                                                                    ),
                                                                                    int(0),
                                                                                ),
                                                                                and(
                                                                                    or(
                                                                                        if_else(
                                                                                            var("is_e"),
                                                                                            bool_lit(false),
                                                                                            bool_lit(true),
                                                                                        ),
                                                                                        p2(
                                                                                            P::Gt,
                                                                                            var("ecnt"),
                                                                                            int(0),
                                                                                        ),
                                                                                    ),
                                                                                    p2(
                                                                                        P::Eq,
                                                                                        var("exp_end"),
                                                                                        var("stop"),
                                                                                    ),
                                                                                ),
                                                                            ),
                                                                            let_in(
                                                                                "mant",
                                                                                if_else(
                                                                                    var("has_dot"),
                                                                                    p2(
                                                                                        P::Append,
                                                                                        p2(
                                                                                            P::Append,
                                                                                            var("wstr"),
                                                                                            str_lit("."),
                                                                                        ),
                                                                                        var("fstr"),
                                                                                    ),
                                                                                    var("wstr"),
                                                                                ),
                                                                                let_in(
                                                                                    "exp_part",
                                                                                    if_else(
                                                                                        var("is_e"),
                                                                                        p2(
                                                                                            P::Append,
                                                                                            if_else(
                                                                                                var("exp_has_sign"),
                                                                                                p2(
                                                                                                    P::Append,
                                                                                                    str_lit("e"),
                                                                                                    p1(
                                                                                                        P::CharToStr,
                                                                                                        var("ec1"),
                                                                                                    ),
                                                                                                ),
                                                                                                str_lit("e"),
                                                                                            ),
                                                                                            var("estr"),
                                                                                        ),
                                                                                        str_lit("e0"),
                                                                                    ),
                                                                                    decode(p2(
                                                                                        P::Append,
                                                                                        if_else(
                                                                                            var("neg"),
                                                                                            str_lit("-"),
                                                                                            str_lit(""),
                                                                                        ),
                                                                                        p2(
                                                                                            P::Append,
                                                                                            var("mant"),
                                                                                            var("exp_part"),
                                                                                        ),
                                                                                    )),
                                                                                ),
                                                                            ),
                                                                            let_in(
                                                                                "word",
                                                                                slice(
                                                                                    "t",
                                                                                    var("start"),
                                                                                    p2(
                                                                                        P::Sub,
                                                                                        var("stop"),
                                                                                        var("start"),
                                                                                    ),
                                                                                ),
                                                                                if_else(
                                                                                    app(
                                                                                        &eq_ci,
                                                                                        vec![
                                                                                            var("word"),
                                                                                            str_lit("infinity"),
                                                                                        ],
                                                                                    ),
                                                                                    decode(if_else(
                                                                                        var("neg"),
                                                                                        str_lit("-inf.0"),
                                                                                        str_lit("+inf.0"),
                                                                                    )),
                                                                                    if_else(
                                                                                        app(
                                                                                            &eq_ci,
                                                                                            vec![
                                                                                                var("word"),
                                                                                                str_lit("nan"),
                                                                                            ],
                                                                                        ),
                                                                                        decode(str_lit("+nan.0")),
                                                                                        fail(),
                                                                                    ),
                                                                                ),
                                                                            ),
                                                                        ),
                                                                    }],
                                                                    None,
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
                            }],
                            None,
                        ),
                    ),
                }],
                None,
            );

            let body = if_else(
                Self::is_null_str("s"),
                fail(),
                let_in(
                    "t",
                    app(&trim_fn, vec![var("s"), var("st")]),
                    let_in(
                        "n",
                        p1(P::StrLen, var("t")),
                        if_else(p2(P::Eq, var("n"), int(0)), fail(), numeric),
                    ),
                ),
            );
            ctx.define(name, &["s", "st"], body);
        });
        app(helper, vec![s, style])
    }
}
