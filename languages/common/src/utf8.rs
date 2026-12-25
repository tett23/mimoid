//! The code points of the strings, which are UTF-8 bytes, for the languages that count them
//! (ADR 0321).

use crate::ir::{
    Fresh, bind, cell, get, if_else, int, let_in, p2, prim, seq, set, var, while_loop,
};
use mimoid::frontend_ir::{FrontendExpr, PrimOp};

/// Byte `i` of the string in the variable `s`.
#[must_use]
pub fn byte_at(s: &str, i: FrontendExpr) -> FrontendExpr {
    p2(PrimOp::StrByteAt, var(s), i)
}

/// The number of bytes of the UTF-8 sequence that starts with byte `b`.
#[must_use]
pub fn utf8_len(b: FrontendExpr) -> FrontendExpr {
    if_else(
        p2(PrimOp::Lt, b.clone(), int(0xC0)),
        int(1),
        if_else(
            p2(PrimOp::Lt, b.clone(), int(0xE0)),
            int(2),
            if_else(p2(PrimOp::Lt, b, int(0xF0)), int(3), int(4)),
        ),
    )
}

/// The code point that starts at byte `i` of `s`, whose sequence has `n` bytes.
pub fn utf8_decode(f: &mut Fresh, s: &str, i: &str, n: &str) -> FrontendExpr {
    let cont = |k: i64| {
        p2(
            PrimOp::BitAnd,
            byte_at(s, p2(PrimOp::Add, var(i), int(k))),
            int(0x3F),
        )
    };
    let sh = |e: FrontendExpr, k: i64| p2(PrimOp::Shl, e, int(k));
    let or_ = |x: FrontendExpr, y: FrontendExpr| p2(PrimOp::BitOr, x, y);
    bind(f, byte_at(s, var(i)), |_, b0| {
        if_else(
            p2(PrimOp::Eq, var(n), int(1)),
            var(b0),
            if_else(
                p2(PrimOp::Eq, var(n), int(2)),
                or_(sh(p2(PrimOp::BitAnd, var(b0), int(0x1F)), 6), cont(1)),
                if_else(
                    p2(PrimOp::Eq, var(n), int(3)),
                    or_(
                        or_(
                            sh(p2(PrimOp::BitAnd, var(b0), int(0x0F)), 12),
                            sh(cont(1), 6),
                        ),
                        cont(2),
                    ),
                    or_(
                        or_(
                            or_(
                                sh(p2(PrimOp::BitAnd, var(b0), int(0x07)), 18),
                                sh(cont(1), 12),
                            ),
                            sh(cont(2), 6),
                        ),
                        cont(3),
                    ),
                ),
            ),
        )
    })
}

/// The number of bytes of the code point in the variable `c` in UTF-8.
#[must_use]
pub fn encoded_len(c: &str) -> FrontendExpr {
    let below = |n: i64| p2(PrimOp::Lt, var(c), int(n));
    if_else(
        below(0x80),
        int(1),
        if_else(
            below(0x800),
            int(2),
            if_else(below(0x1_0000), int(3), int(4)),
        ),
    )
}

/// Writes the code point in `c` at byte `at` of the bytes `buf`, and gives the byte after it.
pub fn encode(f: &mut Fresh, buf: &str, at: &str, c: &str) -> FrontendExpr {
    let put = |k: i64, b: FrontendExpr| {
        prim(
            PrimOp::BytesSet,
            vec![var(buf), p2(PrimOp::Add, var(at), int(k)), b],
        )
    };
    let bits = |shift: i64, mask: i64, mark: i64| {
        let low = p2(
            PrimOp::BitAnd,
            p2(PrimOp::LShr, var(c), int(shift)),
            int(mask),
        );
        p2(PrimOp::BitOr, low, int(mark))
    };
    let next = |n: i64| p2(PrimOp::Add, var(at), int(n));
    let one = seq(f, vec![put(0, var(c))], next(1));
    let two = seq(
        f,
        vec![put(0, bits(6, 0x1F, 0xC0)), put(1, bits(0, 0x3F, 0x80))],
        next(2),
    );
    let three = seq(
        f,
        vec![
            put(0, bits(12, 0x0F, 0xE0)),
            put(1, bits(6, 0x3F, 0x80)),
            put(2, bits(0, 0x3F, 0x80)),
        ],
        next(3),
    );
    let four = seq(
        f,
        vec![
            put(0, bits(18, 0x07, 0xF0)),
            put(1, bits(12, 0x3F, 0x80)),
            put(2, bits(6, 0x3F, 0x80)),
            put(3, bits(0, 0x3F, 0x80)),
        ],
        next(4),
    );
    let below = |n: i64| p2(PrimOp::Lt, var(c), int(n));
    if_else(
        below(0x80),
        one,
        if_else(below(0x800), two, if_else(below(0x1_0000), three, four)),
    )
}

/// Visit the code points of `s` from byte `from` to byte `to`: `step(f, cp)` for each.
pub fn for_chars(
    f: &mut Fresh,
    s: &str,
    from: FrontendExpr,
    to: FrontendExpr,
    step: impl FnOnce(&mut Fresh, &str) -> FrontendExpr,
) -> FrontendExpr {
    cell(f, from, |f, i| {
        bind(f, to, |f, end| {
            let n = f.fresh("_n");
            let ivar = f.fresh("_i");
            let cp = f.fresh("_cp");
            let decode = utf8_decode(f, s, &ivar, &n);
            let body = step(f, &cp);
            let inner = let_in(
                ivar.clone(),
                get(i),
                let_in(
                    n.clone(),
                    utf8_len(byte_at(s, var(&ivar))),
                    let_in(
                        cp,
                        decode,
                        seq(f, vec![body], set(i, p2(PrimOp::Add, var(&ivar), var(&n)))),
                    ),
                ),
            );
            while_loop(p2(PrimOp::Lt, get(i), var(end)), inner)
        })
    })
}

/// The number of code points of `s` between bytes `from` and `to`.
pub fn count_chars(f: &mut Fresh, s: &str, from: FrontendExpr, to: FrontendExpr) -> FrontendExpr {
    cell(f, int(0), |f, c| {
        let lp = for_chars(f, s, from, to, |_, _| {
            set(c, p2(PrimOp::Add, get(c), int(1)))
        });
        seq(f, vec![lp], get(c))
    })
}
