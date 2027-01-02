//! Double-precision math builtins (`floor`, `ceiling`, `pow`) lowered using `PrimOp`s.

use super::{LowerCtx, TAG_TUPLE2};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp as P};
use mimoid_lang_common::ir::{
    and, app, bool_lit, case_expr, float_lit, if_else, int, let_in, make_con, p1, p2, simple_fn,
    var,
};

const TWO_52: f64 = 4_503_599_627_370_496.0;
const TWO_53: f64 = 9_007_199_254_740_992.0;
const LN2_HI: f64 = std::f64::consts::LN_2;
const LN2_LO: f64 = 2.319_046_813_846_299_6e-17;
const LOG2_E: f64 = std::f64::consts::LOG2_E;

fn or(x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    if_else(x, bool_lit(true), y)
}

fn not(x: FrontendExpr) -> FrontendExpr {
    if_else(x, bool_lit(false), bool_lit(true))
}

fn pair(x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    make_con(TAG_TUPLE2, "_Tuple2", vec![x, y])
}

fn unpack(e: FrontendExpr, a: &str, b: &str, body: FrontendExpr) -> FrontendExpr {
    case_expr(
        e,
        vec![FrontendAlt {
            tag: TAG_TUPLE2,
            ctor_name: "_Tuple2".to_owned(),
            bindings: vec![a.to_owned(), b.to_owned()],
            body,
        }],
        None,
    )
}

fn params(ps: &str) -> Vec<String> {
    ps.split(' ').map(str::to_owned).collect()
}

impl LowerCtx {
    /// `floor x` or `ceiling x` on IEEE 754 `Double`.
    pub(super) fn double_round_toward(&mut self, x: FrontendExpr, is_ceil: bool) -> FrontendExpr {
        let name = self.gen_sym(if is_ceil {
            "_rt_double_ceiling"
        } else {
            "_rt_double_floor"
        });
        if self.rt_emitted.borrow_mut().insert(name.clone()) {
            let in_range = p2(P::FLt, p1(P::FAbs, var("x")), float_lit(TWO_52));
            let trunc = p1(P::IntToFloat, p1(P::FloatToInt, var("x")));
            let is_zero = p2(P::FEq, var("x"), float_lit(0.0));
            let zero_preserved = if_else(is_zero, var("x"), var("t"));
            let inner = if is_ceil {
                let neg_frac = and(
                    p2(P::FLt, var("x"), float_lit(0.0)),
                    p2(P::FEq, var("t"), float_lit(0.0)),
                );
                let non_inc = if_else(neg_frac, p1(P::FNeg, float_lit(0.0)), zero_preserved);
                if_else(
                    p2(P::FGt, var("x"), var("t")),
                    p2(P::FAdd, var("t"), float_lit(1.0)),
                    non_inc,
                )
            } else {
                if_else(
                    p2(P::FLt, var("x"), var("t")),
                    p2(P::FSub, var("t"), float_lit(1.0)),
                    zero_preserved,
                )
            };
            let body = if_else(in_range, let_in("t", trunc, inner), var("x"));
            self.funcs.push(simple_fn(&name, false, params("x"), body));
        }
        app(name, vec![x])
    }

    /// `pow x y` on IEEE 754 `Double`, following the double-double implementation in
    /// `FSharpCore.fs` without adding backend primitives.
    pub(super) fn double_pow(&mut self, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
        let name = self.gen_sym("_rt_double_pow");
        if self.rt_emitted.borrow_mut().insert(name.clone()) {
            self.emit_pow_helpers(&name);
        }
        app(name, vec![x, y])
    }

    fn emit_pow_helpers(&mut self, base: &str) {
        let fun = |part: &str| format!("{base}__{part}");
        let dd_sum_fn = fun("dd_sum");
        let dd_add_fn = fun("dd_add");
        let dd_mul_fn = fun("dd_mul");
        let dd_div_fn = fun("dd_div");
        let scale_fn = fun("scale");
        let sig_fn = fun("significand");
        let round_fn = fun("dd_round");
        let log_go_fn = fun("dd_log_go");
        let log_fn = fun("dd_log");
        let exp_ser_fn = fun("dd_exp_series");
        let exp_sq_fn = fun("dd_exp_square");
        let exp_fn = fun("dd_exp");
        let pow_int_fn = fun("pow_int");
        let pos_pow_fn = fun("positive_power");

        let dd_sum = |a: FrontendExpr, b: FrontendExpr| app(&dd_sum_fn, vec![a, b]);
        let dd_add = |a: FrontendExpr, b: FrontendExpr| app(&dd_add_fn, vec![a, b]);
        let dd_mul = |a: FrontendExpr, b: FrontendExpr| app(&dd_mul_fn, vec![a, b]);
        let dd_div = |a: FrontendExpr, b: FrontendExpr| app(&dd_div_fn, vec![a, b]);

        // dd_sum(a, b)
        {
            let s = p2(P::FAdd, var("a"), var("b"));
            let t = p2(P::FSub, var("s"), var("a"));
            let lo = p2(
                P::FAdd,
                p2(P::FSub, var("a"), p2(P::FSub, var("s"), var("t"))),
                p2(P::FSub, var("b"), var("t")),
            );
            let body = let_in("s", s, let_in("t", t, pair(var("s"), lo)));
            self.funcs
                .push(simple_fn(&dd_sum_fn, false, params("a b"), body));
        }

        // dd_add(a, b)
        {
            let body = unpack(
                var("a"),
                "ah",
                "al",
                unpack(
                    var("b"),
                    "bh",
                    "bl",
                    let_in(
                        "s",
                        dd_sum(var("ah"), var("bh")),
                        let_in(
                            "t",
                            dd_sum(var("al"), var("bl")),
                            unpack(
                                var("s"),
                                "sh",
                                "sl",
                                unpack(
                                    var("t"),
                                    "th",
                                    "tl",
                                    unpack(
                                        dd_sum(var("sh"), p2(P::FAdd, var("sl"), var("th"))),
                                        "uh",
                                        "ul",
                                        dd_sum(var("uh"), p2(P::FAdd, var("ul"), var("tl"))),
                                    ),
                                ),
                            ),
                        ),
                    ),
                ),
            );
            self.funcs
                .push(simple_fn(&dd_add_fn, false, params("a b"), body));
        }

        // dd_mul(a, b)
        {
            let split = 134_217_729.0;
            let body = unpack(
                var("a"),
                "ah",
                "al",
                unpack(
                    var("b"),
                    "bh",
                    "bl",
                    let_in(
                        "ta",
                        p2(P::FMul, float_lit(split), var("ah")),
                        let_in(
                            "a1",
                            p2(P::FSub, var("ta"), p2(P::FSub, var("ta"), var("ah"))),
                            let_in(
                                "a2",
                                p2(P::FSub, var("ah"), var("a1")),
                                let_in(
                                    "tb",
                                    p2(P::FMul, float_lit(split), var("bh")),
                                    let_in(
                                        "b1",
                                        p2(P::FSub, var("tb"), p2(P::FSub, var("tb"), var("bh"))),
                                        let_in(
                                            "b2",
                                            p2(P::FSub, var("bh"), var("b1")),
                                            let_in(
                                                "p",
                                                p2(P::FMul, var("ah"), var("bh")),
                                                let_in(
                                                    "e",
                                                    p2(
                                                        P::FAdd,
                                                        p2(
                                                            P::FAdd,
                                                            p2(
                                                                P::FAdd,
                                                                p2(
                                                                    P::FSub,
                                                                    p2(
                                                                        P::FMul,
                                                                        var("a1"),
                                                                        var("b1"),
                                                                    ),
                                                                    var("p"),
                                                                ),
                                                                p2(P::FMul, var("a1"), var("b2")),
                                                            ),
                                                            p2(P::FMul, var("a2"), var("b1")),
                                                        ),
                                                        p2(P::FMul, var("a2"), var("b2")),
                                                    ),
                                                    dd_sum(
                                                        var("p"),
                                                        p2(
                                                            P::FAdd,
                                                            var("e"),
                                                            p2(
                                                                P::FAdd,
                                                                p2(P::FMul, var("ah"), var("bl")),
                                                                p2(P::FMul, var("al"), var("bh")),
                                                            ),
                                                        ),
                                                    ),
                                                ),
                                            ),
                                        ),
                                    ),
                                ),
                            ),
                        ),
                    ),
                ),
            );
            self.funcs
                .push(simple_fn(&dd_mul_fn, false, params("a b"), body));
        }

        // dd_div(a, b)
        {
            let body = unpack(
                var("a"),
                "ah",
                "_al",
                unpack(
                    var("b"),
                    "bh",
                    "_bl",
                    let_in(
                        "q1",
                        p2(P::FDiv, var("ah"), var("bh")),
                        let_in(
                            "r1",
                            dd_add(
                                var("a"),
                                dd_mul(var("b"), pair(p1(P::FNeg, var("q1")), float_lit(0.0))),
                            ),
                            unpack(
                                var("r1"),
                                "r1h",
                                "_r1l",
                                let_in(
                                    "q2",
                                    p2(P::FDiv, var("r1h"), var("bh")),
                                    let_in(
                                        "r2",
                                        dd_add(
                                            var("r1"),
                                            dd_mul(
                                                var("b"),
                                                pair(p1(P::FNeg, var("q2")), float_lit(0.0)),
                                            ),
                                        ),
                                        unpack(
                                            var("r2"),
                                            "r2h",
                                            "_r2l",
                                            let_in(
                                                "q3",
                                                p2(P::FDiv, var("r2h"), var("bh")),
                                                dd_add(
                                                    dd_sum(var("q1"), var("q2")),
                                                    pair(var("q3"), float_lit(0.0)),
                                                ),
                                            ),
                                        ),
                                    ),
                                ),
                            ),
                        ),
                    ),
                ),
            );
            self.funcs
                .push(simple_fn(&dd_div_fn, false, params("a b"), body));
        }

        // scale(x, k)
        {
            let step = |factor: f64, delta: i64| {
                app(
                    &scale_fn,
                    vec![
                        p2(P::FMul, var("x"), float_lit(factor)),
                        p2(P::Add, var("k"), int(delta)),
                    ],
                )
            };
            let body = if_else(
                p2(P::Ge, var("k"), int(512)),
                step(1.340_780_792_994_259_7e154, -512),
                if_else(
                    p2(P::Ge, var("k"), int(32)),
                    step(4_294_967_296.0, -32),
                    if_else(
                        p2(P::Gt, var("k"), int(0)),
                        step(2.0, -1),
                        if_else(
                            p2(P::Le, var("k"), int(-512)),
                            step(7.458_340_731_200_207e-155, 512),
                            if_else(
                                p2(P::Le, var("k"), int(-32)),
                                step(2.328_306_436_538_696_3e-10, 32),
                                if_else(p2(P::Lt, var("k"), int(0)), step(0.5, 1), var("x")),
                            ),
                        ),
                    ),
                ),
            );
            self.funcs
                .push(simple_fn(&scale_fn, false, params("x k"), body));
        }

        // significand(x, e)
        {
            let step = |factor: f64, delta: i64| {
                app(
                    &sig_fn,
                    vec![
                        p2(P::FMul, var("x"), float_lit(factor)),
                        p2(P::Add, var("e"), int(delta)),
                    ],
                )
            };
            let body = if_else(
                p2(P::Ge, var("x"), float_lit(6_074_001_000.0)),
                step(2.328_306_436_538_696_3e-10, 32),
                if_else(
                    p2(P::Ge, var("x"), float_lit(std::f64::consts::SQRT_2)),
                    step(0.5, 1),
                    if_else(
                        p2(P::FLt, var("x"), float_lit(1.6e-10)),
                        step(4_294_967_296.0, -32),
                        if_else(
                            p2(P::FLt, var("x"), float_lit(std::f64::consts::FRAC_1_SQRT_2)),
                            step(2.0, -1),
                            pair(var("x"), var("e")),
                        ),
                    ),
                ),
            );
            self.funcs
                .push(simple_fn(&sig_fn, false, params("x e"), body));
        }

        // dd_round(v, k)
        {
            let scale = |x: FrontendExpr, k: FrontendExpr| app(&scale_fn, vec![x, k]);
            let sig = |x: FrontendExpr, e: FrontendExpr| app(&sig_fn, vec![x, e]);
            let body = unpack(
                var("v"),
                "vh",
                "vl",
                unpack(
                    sig(var("vh"), int(0)),
                    "h",
                    "j",
                    let_in(
                        "l",
                        scale(var("vl"), p2(P::Sub, int(0), var("j"))),
                        let_in(
                            "e",
                            p2(P::Add, var("k"), var("j")),
                            if_else(
                                p2(P::Ge, var("e"), int(-1021)),
                                scale(var("h"), var("e")),
                                if_else(
                                    p2(P::Lt, var("e"), int(-1090)),
                                    float_lit(0.0),
                                    let_in(
                                        "t",
                                        scale(var("h"), p2(P::Add, var("e"), int(1074))),
                                        if_else(
                                            p2(P::FGe, var("t"), float_lit(TWO_52)),
                                            scale(var("h"), var("e")),
                                            let_in(
                                                "u",
                                                scale(var("l"), p2(P::Add, var("e"), int(1074))),
                                                let_in(
                                                    "r",
                                                    p2(P::FAdd, float_lit(TWO_52), var("t")),
                                                    let_in(
                                                        "n",
                                                        p2(P::FSub, var("r"), float_lit(TWO_52)),
                                                        let_in(
                                                            "d",
                                                            p2(P::FSub, var("t"), var("n")),
                                                            let_in(
                                                                "m",
                                                                if_else(
                                                                    and(
                                                                        p2(
                                                                            P::FEq,
                                                                            var("d"),
                                                                            float_lit(0.5),
                                                                        ),
                                                                        p2(
                                                                            P::FGt,
                                                                            var("u"),
                                                                            float_lit(0.0),
                                                                        ),
                                                                    ),
                                                                    p2(
                                                                        P::FAdd,
                                                                        var("n"),
                                                                        float_lit(1.0),
                                                                    ),
                                                                    if_else(
                                                                        and(
                                                                            p2(
                                                                                P::FEq,
                                                                                var("d"),
                                                                                float_lit(-0.5),
                                                                            ),
                                                                            p2(
                                                                                P::FLt,
                                                                                var("u"),
                                                                                float_lit(0.0),
                                                                            ),
                                                                        ),
                                                                        p2(
                                                                            P::FSub,
                                                                            var("n"),
                                                                            float_lit(1.0),
                                                                        ),
                                                                        var("n"),
                                                                    ),
                                                                ),
                                                                p2(
                                                                    P::FMul,
                                                                    var("m"),
                                                                    float_lit(5e-324),
                                                                ),
                                                            ),
                                                        ),
                                                    ),
                                                ),
                                            ),
                                        ),
                                    ),
                                ),
                            ),
                        ),
                    ),
                ),
            );
            self.funcs
                .push(simple_fn(&round_fn, false, params("v k"), body));
        }

        // dd_log_go(n, sum, z) and dd_log(m)
        {
            let term = dd_div(
                pair(float_lit(1.0), float_lit(0.0)),
                pair(p1(P::IntToFloat, var("n")), float_lit(0.0)),
            );
            let next_sum = dd_add(dd_mul(var("sum"), var("z")), term);
            let body = if_else(
                p2(P::Lt, var("n"), int(0)),
                var("sum"),
                app(
                    &log_go_fn,
                    vec![p2(P::Sub, var("n"), int(2)), next_sum, var("z")],
                ),
            );
            self.funcs
                .push(simple_fn(&log_go_fn, false, params("n sum z"), body));

            let s = dd_div(
                pair(p2(P::FSub, var("m"), float_lit(1.0)), float_lit(0.0)),
                dd_sum(var("m"), float_lit(1.0)),
            );
            let body = let_in(
                "s",
                s,
                let_in(
                    "z",
                    dd_mul(var("s"), var("s")),
                    dd_mul(
                        app(
                            &log_go_fn,
                            vec![int(45), pair(float_lit(0.0), float_lit(0.0)), var("z")],
                        ),
                        dd_mul(var("s"), pair(float_lit(2.0), float_lit(0.0))),
                    ),
                ),
            );
            self.funcs
                .push(simple_fn(&log_fn, false, params("m"), body));
        }

        // dd_exp_series(n, sum, t), dd_exp_square(n, v), dd_exp(p)
        {
            let step = dd_add(
                pair(float_lit(1.0), float_lit(0.0)),
                dd_mul(
                    var("sum"),
                    dd_div(var("t"), pair(p1(P::IntToFloat, var("n")), float_lit(0.0))),
                ),
            );
            let body = if_else(
                p2(P::Eq, var("n"), int(0)),
                var("sum"),
                app(
                    &exp_ser_fn,
                    vec![p2(P::Sub, var("n"), int(1)), step, var("t")],
                ),
            );
            self.funcs
                .push(simple_fn(&exp_ser_fn, false, params("n sum t"), body));

            let sq_body = if_else(
                p2(P::Eq, var("n"), int(0)),
                var("v"),
                app(
                    &exp_sq_fn,
                    vec![p2(P::Sub, var("n"), int(1)), dd_mul(var("v"), var("v"))],
                ),
            );
            self.funcs
                .push(simple_fn(&exp_sq_fn, false, params("n v"), sq_body));

            let exp_body = unpack(
                var("p"),
                "ph",
                "_pl",
                let_in(
                    "q",
                    p2(P::FMul, var("ph"), float_lit(LOG2_E)),
                    let_in(
                        "k",
                        p1(
                            P::FloatToInt,
                            if_else(
                                p2(P::FGe, var("q"), float_lit(0.0)),
                                p2(P::FAdd, var("q"), float_lit(0.5)),
                                p2(P::FSub, var("q"), float_lit(0.5)),
                            ),
                        ),
                        let_in(
                            "kf",
                            p1(P::IntToFloat, var("k")),
                            let_in(
                                "r",
                                dd_add(
                                    var("p"),
                                    dd_mul(
                                        pair(float_lit(LN2_HI), float_lit(LN2_LO)),
                                        pair(p1(P::FNeg, var("kf")), float_lit(0.0)),
                                    ),
                                ),
                                let_in(
                                    "t",
                                    dd_mul(var("r"), pair(float_lit(0.003_906_25), float_lit(0.0))),
                                    pair(
                                        app(
                                            &exp_sq_fn,
                                            vec![
                                                int(8),
                                                app(
                                                    &exp_ser_fn,
                                                    vec![
                                                        int(11),
                                                        pair(float_lit(1.0), float_lit(0.0)),
                                                        var("t"),
                                                    ],
                                                ),
                                            ],
                                        ),
                                        var("k"),
                                    ),
                                ),
                            ),
                        ),
                    ),
                ),
            );
            self.funcs
                .push(simple_fn(&exp_fn, false, params("p"), exp_body));
        }

        // pow_int(b, n, acc) and positive_power(x, y)
        {
            let next_val = if_else(
                p2(P::Eq, p2(P::Mod, var("n"), int(2)), int(1)),
                dd_mul(var("acc"), var("b")),
                var("acc"),
            );
            let body = if_else(
                p2(P::Eq, var("n"), int(0)),
                var("acc"),
                let_in(
                    "next",
                    next_val,
                    if_else(
                        p2(P::Eq, var("n"), int(1)),
                        var("next"),
                        app(
                            &pow_int_fn,
                            vec![
                                dd_mul(var("b"), var("b")),
                                p2(P::Div, var("n"), int(2)),
                                var("next"),
                            ],
                        ),
                    ),
                ),
            );
            self.funcs
                .push(simple_fn(&pow_int_fn, false, params("b n acc"), body));

            let dd_round = |v: FrontendExpr, k: FrontendExpr| app(&round_fn, vec![v, k]);
            let pos_inf = p2(P::FDiv, float_lit(1.0), float_lit(0.0));
            let small_int_branch = let_in(
                "v",
                if_else(
                    p2(P::FEq, var("m"), float_lit(1.0)),
                    pair(float_lit(1.0), float_lit(0.0)),
                    app(
                        &pow_int_fn,
                        vec![
                            pair(var("m"), float_lit(0.0)),
                            var("n"),
                            pair(float_lit(1.0), float_lit(0.0)),
                        ],
                    ),
                ),
                if_else(
                    p2(P::FLt, var("y"), float_lit(0.0)),
                    dd_round(
                        dd_div(pair(float_lit(1.0), float_lit(0.0)), var("v")),
                        p2(P::Sub, int(0), p2(P::Mul, var("e"), var("n"))),
                    ),
                    dd_round(var("v"), p2(P::Mul, var("e"), var("n"))),
                ),
            );
            let general_branch = let_in(
                "logx",
                dd_add(
                    dd_mul(
                        pair(var("ef"), float_lit(0.0)),
                        pair(float_lit(LN2_HI), float_lit(LN2_LO)),
                    ),
                    var("logm"),
                ),
                unpack(
                    app(
                        &exp_fn,
                        vec![dd_mul(pair(var("y"), float_lit(0.0)), var("logx"))],
                    ),
                    "rv",
                    "rk",
                    dd_round(var("rv"), var("rk")),
                ),
            );
            let body = unpack(
                app(&sig_fn, vec![var("x"), int(0)]),
                "m",
                "e",
                let_in(
                    "ef",
                    p1(P::IntToFloat, var("e")),
                    let_in(
                        "logm",
                        app(&log_fn, vec![var("m")]),
                        unpack(
                            var("logm"),
                            "logh",
                            "_logl",
                            let_in(
                                "estimate",
                                p2(
                                    P::FMul,
                                    var("y"),
                                    p2(
                                        P::FAdd,
                                        p2(P::FMul, var("ef"), float_lit(LN2_HI)),
                                        var("logh"),
                                    ),
                                ),
                                if_else(
                                    p2(P::FGt, var("estimate"), float_lit(720.0)),
                                    pos_inf,
                                    if_else(
                                        p2(P::FLt, var("estimate"), float_lit(-760.0)),
                                        float_lit(0.0),
                                        let_in(
                                            "a",
                                            p1(P::FAbs, var("y")),
                                            let_in(
                                                "n",
                                                if_else(
                                                    p2(P::FLe, var("a"), float_lit(2000.0)),
                                                    p1(P::FloatToInt, var("a")),
                                                    int(0),
                                                ),
                                                let_in(
                                                    "nf",
                                                    p1(P::IntToFloat, var("n")),
                                                    if_else(
                                                        and(
                                                            p2(P::FEq, var("nf"), var("a")),
                                                            or(
                                                                p2(
                                                                    P::FLe,
                                                                    var("a"),
                                                                    float_lit(64.0),
                                                                ),
                                                                p2(
                                                                    P::FEq,
                                                                    var("m"),
                                                                    float_lit(1.0),
                                                                ),
                                                            ),
                                                        ),
                                                        small_int_branch,
                                                        general_branch,
                                                    ),
                                                ),
                                            ),
                                        ),
                                    ),
                                ),
                            ),
                        ),
                    ),
                ),
            );
            self.funcs
                .push(simple_fn(&pos_pow_fn, false, params("x y"), body));
        }

        // base(x, y): IEEE 754 special cases + dispatch to positive_power
        let inf = p2(P::FDiv, float_lit(1.0), float_lit(0.0));
        let nan = p2(P::FSub, var("inf"), var("inf"));
        let bool_eq = |a: FrontendExpr, b: FrontendExpr| {
            let_in("be_b", b, if_else(a, var("be_b"), not(var("be_b"))))
        };
        let inf_y_branch = if_else(
            p2(P::FEq, var("ax"), float_lit(1.0)),
            float_lit(1.0),
            if_else(
                bool_eq(
                    p2(P::FGt, var("ax"), float_lit(1.0)),
                    p2(P::FGt, var("y"), float_lit(0.0)),
                ),
                var("inf"),
                float_lit(0.0),
            ),
        );
        let core_r = if_else(
            or(
                p2(P::FEq, var("ax"), float_lit(0.0)),
                p2(P::FEq, var("ax"), var("inf")),
            ),
            if_else(
                bool_eq(
                    p2(P::FEq, var("ax"), float_lit(0.0)),
                    p2(P::FGt, var("y"), float_lit(0.0)),
                ),
                float_lit(0.0),
                var("inf"),
            ),
            if_else(
                and(var("negative"), not(var("whole"))),
                nan,
                if_else(
                    p2(P::FEq, var("ax"), float_lit(1.0)),
                    float_lit(1.0),
                    app(&pos_pow_fn, vec![var("ax"), var("y")]),
                ),
            ),
        );
        let body = let_in(
            "inf",
            inf,
            if_else(
                or(
                    p2(P::FEq, var("y"), float_lit(0.0)),
                    p2(P::FEq, var("x"), float_lit(1.0)),
                ),
                float_lit(1.0),
                if_else(
                    or(
                        p2(P::FNe, var("x"), var("x")),
                        p2(P::FNe, var("y"), var("y")),
                    ),
                    p2(P::FSub, var("inf"), var("inf")),
                    let_in(
                        "ax",
                        p1(P::FAbs, var("x")),
                        let_in(
                            "ay",
                            p1(P::FAbs, var("y")),
                            if_else(
                                p2(P::FEq, var("ay"), var("inf")),
                                inf_y_branch,
                                let_in(
                                    "small",
                                    p2(P::FLt, var("ay"), float_lit(TWO_53)),
                                    let_in(
                                        "n",
                                        if_else(var("small"), p1(P::FloatToInt, var("ay")), int(0)),
                                        let_in(
                                            "nf",
                                            p1(P::IntToFloat, var("n")),
                                            let_in(
                                                "whole",
                                                or(
                                                    not(var("small")),
                                                    p2(P::FEq, var("nf"), var("ay")),
                                                ),
                                                let_in(
                                                    "odd",
                                                    and(
                                                        var("small"),
                                                        and(
                                                            p2(P::FEq, var("nf"), var("ay")),
                                                            p2(
                                                                P::Eq,
                                                                p2(P::Mod, var("n"), int(2)),
                                                                int(1),
                                                            ),
                                                        ),
                                                    ),
                                                    let_in(
                                                        "negative",
                                                        p2(
                                                            P::Lt,
                                                            p1(P::FloatToBits, var("x")),
                                                            int(0),
                                                        ),
                                                        let_in(
                                                            "r",
                                                            core_r,
                                                            if_else(
                                                                and(var("negative"), var("odd")),
                                                                p1(P::FNeg, var("r")),
                                                                var("r"),
                                                            ),
                                                        ),
                                                    ),
                                                ),
                                            ),
                                        ),
                                    ),
                                ),
                            ),
                        ),
                    ),
                ),
            ),
        );
        self.funcs.push(simple_fn(base, false, params("x y"), body));
    }
}
