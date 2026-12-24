#!/usr/bin/env python3
"""Checks the floating-point functions of the Haskell frontend (ADR 0181).

    scripts/check-float-functions.py vectors > languages/haskell/tests/data/adr0181-math.txt
    scripts/check-float-functions.py tables
    scripts/check-float-functions.py check [--jobs N] [FUNCTION ...]

`vectors` writes the arguments of the tests and the nearest `Double` of each result. The results
come from `decimal` alone, with 130 digits, and are computed again with 260 digits to see that the
rounded value stays the same. A result of `**` that seems to be halfway between two `Double`
values is confirmed with exact integers.

`tables` writes the tables and the constants for `Prelude.hs`.

`check` holds a copy of the short and the long computation that the ADR describes, and compares
the long one with `decimal`, the short one with the long one, and the error of the short one with
its bound. It also compares the file of `vectors` with the long computation, and the tables of
`Prelude.hs` with the ones here. It exits with 1 when
something does not hold. The random arguments depend only on `SEED`.
"""

import argparse
import math
import random
import re
import struct
import sys
from decimal import ROUND_HALF_EVEN, Context, Decimal, localcontext
from decimal import __libmpdec_version__ as LIBMPDEC
from fractions import Fraction
from functools import lru_cache
from math import isqrt
from multiprocessing import Pool
from pathlib import Path

SEED = 20261223
DIGITS = 130
INF = math.inf
MAX = sys.float_info.max
UNARY = (
    "exp log sin cos tan asin acos atan sinh cosh tanh asinh acosh atanh log1p expm1"
).split()
FUNCTIONS = [*UNARY, "**"]
ODD = {"sin", "tan", "asin", "atan", "sinh", "tanh", "asinh", "atanh"}
VECTORS = Path(__file__).parent.parent / "languages/haskell/tests/data/adr0181-math.txt"


def bits(x):
    return struct.unpack(">Q", struct.pack(">d", x))[0]


def of_bits(n):
    return struct.unpack(">d", struct.pack(">Q", n))[0]


def nearest(q):
    """The `Double` nearest to a rational number, rounded once, ties to even."""
    try:
        return float(q)
    except OverflowError:
        return INF if q > 0 else -INF


# --- The reference: `decimal` ------------------------------------------------------------------


def precision(digits):
    wide = Context(prec=digits, rounding=ROUND_HALF_EVEN, Emax=10**17, Emin=-(10**17), traps=[])
    return localcontext(wide)


@lru_cache(maxsize=None)
def ref_pi():
    """Pi with more than 1000 digits, by the arithmetic-geometric mean."""
    with precision(1050):
        a, b, t, p = Decimal(1), 1 / Decimal(2).sqrt(), Decimal("0.25"), 1
        for _ in range(11):
            a, b, c = (a + b) / 2, (a * b).sqrt(), a
            t -= p * (c - a) ** 2
            p *= 2
        return (a + b) ** 2 / (4 * t)


def ref_sincos(x, digits):
    with precision(digits + 60 + max(0, x.adjusted())):
        half = ref_pi() / 2
        q = (x / half).to_integral_value()
        r = x - q * half
    with precision(digits + 20):
        small = Decimal(10) ** -(digits + 10)
        s, t, n = r, r, 1
        while abs(t) > abs(s) * small:
            t *= -r * r / ((n + 1) * (n + 2))
            n += 2
            s += t
        c, t, n = Decimal(1), Decimal(1), 0
        while abs(t) > small:
            t *= -r * r / ((n + 1) * (n + 2))
            n += 2
            c += t
        return [(s, c), (c, -s), (-s, -c), (-c, s)][int(q) % 4]


def ref_atan(x, digits):
    k = 0
    while abs(x) > Decimal("0.05"):
        x /= 1 + (1 + x * x).sqrt()
        k += 1
    small = Decimal(10) ** -(digits + 10)
    s, t, n = x, x, 1
    while abs(t) > abs(s) * small:
        t *= -x * x
        n += 2
        s += t / n
    return s * 2**k


def ref_unary(name, x, digits):
    if name in ("sin", "cos", "tan"):
        s, c = ref_sincos(x, digits)
        with precision(digits):
            return {"sin": s, "cos": c, "tan": s / c}[name]
    # A small argument loses digits when it is added to 1.
    with precision(digits + 40 + 2 * max(0, -x.adjusted())):
        one = Decimal(1)
        if name == "exp":
            return x.exp()
        if name == "expm1":
            return x.exp() - 1
        if name == "log":
            return x.ln()
        if name == "log1p":
            return (1 + x).ln()
        if name == "atan":
            return ref_atan(x, digits)
        if name == "asin":
            root = ((1 - x) * (1 + x)).sqrt()
            return ref_atan(x / root, digits) if root else (ref_pi() / 2).copy_sign(x)
        if name == "acos":
            return 2 * ref_atan(((1 - x) / (1 + x)).sqrt(), digits) if x != -1 else +ref_pi()
        if name == "asinh":
            return (abs(x) + (x * x + 1).sqrt()).ln().copy_sign(x)
        if name == "acosh":
            return (x + ((x - 1) * (x + 1)).sqrt()).ln()
        if name == "atanh":
            return ((1 + x) / (1 - x)).ln() / 2
        if name == "tanh" and abs(x) > 1000:
            return one.copy_sign(x)
        up, down = x.exp(), (-x).exp()
        if name == "sinh":
            return (up - down) / 2
        if name == "cosh":
            return (up + down) / 2
        if name == "tanh":
            return (up - down) / (up + down)
    raise ValueError(name)


def ref_power(x, y, digits):
    """`x ** y` for a finite `x` other than 0, and an integer `y` when `x` is negative."""
    sign = -1 if x < 0 and y % 2 == 1 else 1
    with precision(digits + 20):
        value = (Decimal(y) * Decimal(abs(x)).ln()).exp()
        if value.is_infinite() or not value or abs(value.adjusted()) > 1000:
            return sign * float(value)
        near = Fraction(value)
        shift = 54 - near.numerator.bit_length() + near.denominator.bit_length()
        near = Fraction(round(near * Fraction(2) ** shift)) / Fraction(2) ** shift
        close = abs(Fraction(value) - near) <= near * Fraction(1, 10 ** (digits - 10))
    if close:
        # The digits do not tell a halfway case from a value beside it, so check the equation.
        n, d = y.as_integer_ratio()
        rounded = nearest(near)
        halfway = math.isinf(rounded) or Fraction(rounded) != near
        assert not halfway or is_power(near, Fraction(abs(x)), n, d), (x, y)
        return sign * rounded
    return sign * float(value)


def is_power(z, x, n, d):
    """Whether `z ** d == x ** n`."""
    parts = [(v.numerator, v.denominator) for v in (z, x)]
    if all(1 in p and (p[0] * p[1]).bit_count() == 1 for p in parts):
        log2 = [p[0].bit_length() - p[1].bit_length() for p in parts]
        return log2[0] * d == log2[1] * n
    return max(abs(n), d) < 1 << 12 and z**d == x**n


def reference(name, args, digits=DIGITS):
    if name == "**":
        return ref_power(*args, digits)
    return float(ref_unary(name, Decimal(args[0]), digits))


# --- The long computation: fixed-point integers --------------------------------------------------
#
# A result is `(value, shift, error)`: the number is `value * 2^-shift`, and `error` is a bound of
# the error in the same unit. ERROR covers the truncations of one series and its constants.

ERROR = 1 << 10


def fixed(x, p):
    m, d = x.as_integer_ratio()
    return (m << p) // d


@lru_cache(maxsize=None)
def long_pi(p):
    """`pi * 2^p`, by the formula of Machin."""
    q = p + 20

    def atan_inverse(n):
        t = s = (1 << q) // n
        k, sign = 1, -1
        while t:
            t //= n * n
            k += 2
            s += sign * (t // k)
            sign = -sign
        return s

    return (4 * (4 * atan_inverse(5) - atan_inverse(239))) >> 20


@lru_cache(maxsize=None)
def long_ln2(p):
    return 2 * atanh_series(fixed(Fraction(1, 3), p + 20), p + 20) >> 20


def atanh_series(s, p):
    square = s * s >> p
    t = r = s
    k = 1
    while abs(t) > 1:
        t = t * square >> p
        k += 2
        r += t // k
    return r


def long_exp(x, p):
    """`(e, k)` with `exp x = e * 2^(k - p)`, for a fixed-point `x`."""
    ln2 = long_ln2(p + 16)
    k = ((x << 17) + ln2) // (2 * ln2)
    r = ((x << 16) - k * ln2) >> 16
    t = s = 1 << p
    n = 0
    while abs(t) > 1:
        n += 1
        t = (t * r >> p) // n
        s += t
    return s, k


def long_expm1(x, p):
    e, k = long_exp(x, p)
    return (e << k if k >= 0 else e >> -k) - (1 << p)


def long_log(v, s, p):
    """`log (v * 2^-s)` for an integer `v`."""
    q = p + 20
    k = v.bit_length() - s
    m = v << q >> v.bit_length()
    if m * m < 1 << (2 * q - 1):
        m *= 2
        k -= 1
    one = 1 << q
    ratio = ((m - one) << q) // (m + one)
    return (2 * atanh_series(ratio, q) + k * long_ln2(q)) >> 20


def long_atan(y, x, p):
    """`atan (y / x)` for integers `y >= 0` and `x >= 0`."""
    inverse = y > x
    if inverse:
        y, x = x, y
    q = p + 20
    one = 1 << q
    t = (y << q) // x
    for _ in range(3):
        t = (t << q) // (one + isqrt(one * one + t * t))
    square = t * t >> q
    r, k, sign = t, 1, -1
    while t:
        t = t * square >> q
        k += 2
        r += sign * (t // k)
        sign = -sign
    r = r * 8 >> 20
    return (long_pi(p) >> 1) - r if inverse else r


def long_sincos(x, p):
    q = p + max(0, math.frexp(x)[1]) + 4
    fx = fixed(x, q)
    half = long_pi(q + 1) >> 2
    n = (2 * fx + half) // (2 * half)
    r = (fx - n * half) >> (q - p)
    square = r * r >> p

    def series(first, k):
        t = s = first
        while abs(t) > 1:
            t = -(t * square >> p) // ((k + 1) * (k + 2))
            k += 2
            s += t
        return s

    s, c = series(r, 1), series(1 << p, 0)
    return [(s, c), (c, -s), (-s, -c), (-c, s)][n & 3]


def long_unary(name, x, p):
    one = 1 << p
    m, d = x.as_integer_ratio()
    s = d.bit_length() - 1
    if name == "exp":
        e, k = long_exp(fixed(x, p), p)
        return e, p - k, ERROR
    if name == "expm1":
        if x > 60:
            e, k = long_exp(fixed(x, p), p)
            return e - (one >> k), p - k, ERROR
        return long_expm1(fixed(x, p), p), p, ERROR << max(0, int(x * 1.5) + 1)
    if name == "log":
        return long_log(m, s, p), p, ERROR
    if name == "log1p":
        return long_log(m + d, s, p), p, ERROR
    if name in ("sin", "cos"):
        return long_sincos(x, p)[name == "cos"], p, ERROR
    if name == "tan":
        si, co = long_sincos(x, p)
        q = (si << p) // co
        return q, p, (ERROR << p) // abs(co) * (abs(q >> p) + 2) + 1
    if name == "atan":
        return long_atan(m, d, p), p, ERROR
    if name == "asin":
        return long_atan(m << p, isqrt((d * d - m * m) << (2 * p)), p), p, ERROR
    if name == "acos":
        v = long_atan(isqrt((d * d - m * m) << (2 * p)), abs(m) << p, p)
        return (v if x > 0 else long_pi(p) - v), p, ERROR
    if name in ("sinh", "cosh"):
        e, k = long_exp(fixed(x, p), p)
        inverse = (one * one // e) >> (2 * k)
        return (e - inverse if name == "sinh" else e + inverse), p - k + 1, 2 * ERROR
    if name == "tanh":
        e = long_expm1(fixed(2 * x, p), p)
        return (e << p) // (e + 2 * one), p, 4 * ERROR
    if name in ("asinh", "acosh"):
        square = m * m + (d * d if name == "asinh" else -d * d)
        return long_log((m << p) + isqrt(square << (2 * p)), s + p, p), p, ERROR
    if name == "atanh":
        return long_log(((d + m) << (p + 60)) // (d - m), p + 60, p), p + 1, ERROR
    raise ValueError(name)


def long_power(x, y, p):
    m, d = x.as_integer_ratio()
    a, b = y.as_integer_ratio()
    guard = max(0, math.frexp(y)[1])
    log = long_log(m, d.bit_length() - 1, p + guard)
    e, k = long_exp((log * a) >> (guard + b.bit_length() - 1), p)
    return e, p - k, 4 * ERROR


def long_terms(name, args, p):
    """The result for arguments that `prepare` returns."""
    return long_power(*args, p) if name == "**" else long_unary(name, args[0], p)


def scaled(v, s):
    return Fraction(v << -s) if s < 0 else Fraction(v, 1 << s)


def long_value(name, args):
    p = 256
    while True:
        v, s, e = long_terms(name, args, p)
        low, high = nearest(scaled(v - e, s)), nearest(scaled(v + e, s))
        if low == high:
            return low
        p *= 2


def exact_power(x, y):
    """`x ** y` when it has at most 54 significant bits, or None."""
    m, d = x.as_integer_ratio()
    e = 1 - d.bit_length()
    while m % 2 == 0:
        m //= 2
        e += 1
    a, b = y.as_integer_ratio()
    for _ in range(b.bit_length() - 1):
        r = isqrt(m)
        if r * r != m or e % 2:
            return None
        m, e = r, e // 2
    if m == 1:
        return Fraction(2) ** max(-2000, min(2000, e * a))
    if a < 0 or a * (m.bit_length() - 1) > 54:
        return None
    v = m**a
    return v * Fraction(2) ** (e * a) if v.bit_length() <= 54 else None


# --- The tables of the short computation ---------------------------------------------------------


def pair(d):
    h = float(d)
    return h, float(d - Decimal(h))


def cut(d, n):
    """The first `n` significant bits of a number."""
    scale = Decimal(2) ** (n - math.frexp(float(d))[1])
    return float((d * scale).to_integral_value(rounding="ROUND_FLOOR") / scale)


with precision(100):
    _PI, _LN2 = +ref_pi(), Decimal(2).ln()
    EXP_TABLE = [pair(Decimal(2) ** (Decimal(i) / 64)) for i in range(64)]
    EXP_STEP = _LN2 / 64
    EXP_STEP_1 = math.floor(float(EXP_STEP) * 2**43) / 2.0**43
    EXP_STEP_2 = float(EXP_STEP - Decimal(EXP_STEP_1))
    EXP_INVERSE = float(64 / _LN2)
    LN2_1 = math.floor(float(_LN2) * 2**42) / 2.0**42
    LN2_2 = float(_LN2 - Decimal(LN2_1))
    LOG_TABLE = {}
    for _i in range(90, 182):
        _r = 1.0 if _i in (127, 128) else round(512 / ((_i + 0.5) / 128)) / 512
        LOG_TABLE[_i] = (_r, *pair(-Decimal(_r).ln()))
    SIN_TABLE = [pair(ref_sincos(_PI * i / 128, 60)[0]) for i in range(65)]
    SIN_TABLE[0], SIN_TABLE[64] = (0.0, 0.0), (1.0, 0.0)
    SIN_STEP = _PI / 128
    SIN_STEP_1 = cut(SIN_STEP, 33)
    SIN_STEP_2 = cut(SIN_STEP - Decimal(SIN_STEP_1), 33)
    SIN_STEP_3 = float(SIN_STEP - Decimal(SIN_STEP_1) - Decimal(SIN_STEP_2))
    SIN_INVERSE = float(128 / _PI)
    ATAN_TABLE = [pair(ref_atan(Decimal(i) / 64, 60)) if i else (0.0, 0.0) for i in range(65)]
    HALF_PI = pair(_PI / 2)
_BITS = (1 << 2700) // long_pi(1387)  # 2^1312 * 2 / pi, and one bit more or less
_BITS >>= _BITS.bit_length() - 1312
TWO_OVER_PI = [_BITS >> 32 * (40 - _i) & 0xFFFFFFFF for _i in range(41)]


# --- The short computation: `Double` alone -------------------------------------------------------
#
# A pair `(h, l)` is the number `h + l`. A result is `(h, l, k, e)`: the number is
# `(h + l) * 2^k`, and `e` is a bound of the error of `h + l`.

ONE = (1.0, 0.0)


def two_sum(a, b):
    s = a + b
    t = s - a
    return s, (a - (s - t)) + (b - t)


def quick_sum(a, b):
    s = a + b
    return s, b - (s - a)


def split(a):
    t = 134217729.0 * a
    h = t - (t - a)
    return h, a - h


def two_product(a, b):
    p = a * b
    (ah, al), (bh, bl) = split(a), split(b)
    return p, ((ah * bh - p) + ah * bl + al * bh) + al * bl


def negate(x):
    return -x[0], -x[1]


def add(x, y):
    s, e = two_sum(x[0], y[0])
    return quick_sum(s, e + (x[1] + y[1]))


def multiply(x, y):
    p, e = two_product(x[0], y[0])
    return quick_sum(p, e + (x[0] * y[1] + x[1] * y[0]))


def divide(x, y):
    q = x[0] / y[0]
    p, e = two_product(q, y[0])
    return quick_sum(q, ((x[0] - p) - e + x[1] - q * y[1]) / y[0])


def root(x):
    if x[0] == 0:
        return 0.0, 0.0
    a = math.sqrt(x[0])
    p, e = two_product(a, a)
    return quick_sum(a, ((x[0] - p) - e + x[1]) / (a + a))


def poly(z, *coefficients):
    r = coefficients[-1]
    for c in coefficients[-2::-1]:
        r = c + z * r
    return r


EXP_POLY = [1 / 2, 1 / 6, 1 / 24, 1 / 120, 1 / 720, 1 / 5040]
EXPM1_POLY = [1 / 6, 1 / 24, 1 / 120, 1 / 720, 1 / 5040, 1 / 40320]
LOG_POLY = [1 / 3, -1 / 4, 1 / 5, -1 / 6, 1 / 7, -1 / 8, 1 / 9, -1 / 10]
SIN_POLY = [-1 / 6, 1 / 120, -1 / 5040, 1 / 362880]
COS_POLY = [-1 / 2, 1 / 24, -1 / 720, 1 / 40320]
ATAN_POLY = [-1 / 3, 1 / 5, -1 / 7, 1 / 9, -1 / 11]


def exp_part(h, l):
    """`(pair, k)` with `exp (h + l) = pair * 2^k`."""
    n = math.floor(h * EXP_INVERSE + 0.5)
    rh, rl = two_sum(h - n * EXP_STEP_1, l - n * EXP_STEP_2)
    p = rh * rh * poly(rh, *EXP_POLY)
    th, tl = EXP_TABLE[n & 63]
    ph, pl = two_product(th, rh)
    a, b = quick_sum(th, ph)
    return quick_sum(a, b + (pl + tl + th * (p + rl) + tl * rh)), n >> 6


def expm1_part(h):
    if abs(h) < 0.0054:
        qh, ql = two_product(h, h)
        a, b = quick_sum(h, 0.5 * qh)
        return quick_sum(a, b + (0.5 * ql + h * qh * poly(h, *EXPM1_POLY)))
    (a, b), k = exp_part(h, 0.0)
    p = math.ldexp(1.0, k)
    return add((-1.0, 0.0), (a * p, b * p))


def log1p_series(zh, zl):
    qh, ql = two_product(zh, zh)
    a, b = quick_sum(zh, -0.5 * qh)
    return a, b + (zl - 0.5 * ql - zh * zl + zh * qh * poly(zh, *LOG_POLY))


def log_part(h, l=0.0, extra=0):
    """`log ((h + l) * 2^extra)`."""
    m, k = math.frexp(h)
    if m < 0.7071067811865476:
        m *= 2
        k -= 1
    l = math.ldexp(l, -k)
    k += extra
    r, th, tl = LOG_TABLE[int(m * 128)]
    ph, pl = two_product(r, m)
    a, b = log1p_series(*two_sum(ph - 1.0, pl + r * l))
    if k == 0 and r == 1.0:
        return quick_sum(a, b)
    s, e = two_sum(k * LN2_1, th)
    s, f = two_sum(s, a)
    return quick_sum(s, f + (e + (b + tl + k * LN2_2)))


def log1p_part(u):
    if abs(u[0]) < 0.0077:
        return quick_sum(*log1p_series(*u))
    s, e = two_sum(1.0, u[0])
    return log_part(*quick_sum(s, e + u[1]))


def reduce_large(x):
    """The quadrant of `x`, and the rest, from 320 bits of `2 / pi` in words of 32 bits."""
    m, e = math.frexp(x)
    m, e = int(m * 2**53), e - 53
    skip = max(0, e - 2) >> 5  # these words give multiples of 4
    high, low = m >> 27, m & 0x7FFFFFF
    words, carry = [], 0  # the product, the least word first
    for i in range(skip + 9, skip - 1, -1):
        w = TWO_OVER_PI[i]
        t = high * w
        acc = carry + low * w + ((t & 31) << 27)
        assert acc < 1 << 63
        words.append(acc & 0xFFFFFFFF)
        carry = (acc >> 32) + (t >> 5)
    words += [carry & 0xFFFFFFFF, carry >> 32]
    below = 32 * (skip + 10) - e
    j, r = below >> 5, below & 31
    aligned = [(b << 32 | a) >> r & 0xFFFFFFFF for a, b in zip(words, [*words[1:], 0])]
    q, f = aligned[j] & 3, aligned[j - 1 :: -1]
    sign = 1.0
    if f[0] >> 31:
        q, f, sign = q + 1, [0xFFFFFFFF - w for w in f], -1.0
    unit = 2.0**-32
    while f[0] == 0:
        f, unit = f[1:], unit * 2.0**-32
    d = [w * unit * 2.0 ** (-32 * i) for i, w in enumerate(f[:5])]
    a, b = quick_sum(d[0], d[1])
    c, g = quick_sum(d[2], d[3])
    s, t = quick_sum(a, c)
    h, l = quick_sum(s, ((t + b) + g) + d[4])
    return q, multiply((sign * h, sign * l), HALF_PI)


def sincos_part(x):
    """The sine and the cosine of `x > 0`, and the part of the error from the reduction."""
    if x < 3e4:
        n = math.floor(x * SIN_INVERSE + 0.5)
        h, l = two_sum(x - n * SIN_STEP_1, -(n * SIN_STEP_2))
        l -= n * SIN_STEP_3
        error = n * 2.0**-122
    else:
        q, (h0, l0) = reduce_large(x)
        n = math.floor(h0 * SIN_INVERSE + 0.5)
        h, l = two_sum(h0 - n * SIN_STEP_1, -(n * SIN_STEP_2))
        l += l0 - n * SIN_STEP_3
        n += 64 * q
        error = 2.0**-100 * abs(h0)
    rh, rl = quick_sum(h, l)
    z = rh * rh
    sm, cm = rh * z * poly(z, *SIN_POLY), z * poly(z, *COS_POLY)
    (sh, sl), (ch, cl) = SIN_TABLE[n & 63], SIN_TABLE[64 - (n & 63)]
    ph, pl = two_product(ch, rh)
    a, b = two_sum(sh, ph)
    s = quick_sum(a, b + (pl + sl + cl * rh + ch * (rl + sm) + sh * (cm - rh * rl)))
    ph, pl = two_product(sh, rh)
    a, b = two_sum(ch, -ph)
    c = quick_sum(a, b + (cl - pl - sl * rh - sh * (rl + sm) + ch * (cm - rh * rl)))
    s, c = [(s, c), (c, negate(s)), (negate(s), negate(c)), (negate(c), s)][(n >> 6) & 3]
    return s, c, error


def atan_part(y, x):
    """`atan (y / x)` for pairs `y >= 0` and `x > 0`."""
    swap = y[0] > x[0]
    if swap:
        y, x = x, y
    i = int(y[0] / x[0] * 64 + 0.5)
    t = i / 64
    if i:
        p, q = two_product(t, x[0]), two_product(t, y[0])
        y, x = (
            add((y[0] - p[0], y[1]), (-p[1], -t * x[1])),
            add(x, (q[0], q[1] + t * y[1])),
        )
    zh, zl = divide(y, x)
    z = zh * zh
    a, b = two_sum(ATAN_TABLE[i][0], zh)
    r = quick_sum(a, b + (zl + ATAN_TABLE[i][1] + zh * z * poly(z, *ATAN_POLY)))
    return add(HALF_PI, negate(r)) if swap else r


# The bounds of the error of each function, as in 2^-n, and the arguments from which the second one
# counts. `check` compares them with those in `Prelude.hs`.
ERRORS = {
    "exp": (65,),
    "expm1": (63, 65, 0.0054),
    "log": (64,),
    "log1p": (63,),
    "sin": (62,),
    "cos": (62,),
    "tan": (61,),
    "asin": (64,),
    "acos": (63,),
    "atan": (64, 59),
    "sinh": (63, 64, 0.0054),
    "cosh": (65,),
    "tanh": (63, 65, 0.0027),
    "asinh": (63,),
    "acosh": (63,),
    "atanh": (63,),
    "**": (65,),
}


def bound(value, relative, absolute=0.0, k=0):
    return *value, k, abs(value[0]) * relative + absolute


def short_terms(name, args):
    """The result for arguments that `prepare` returns, or None where the ADR uses the long one."""
    x = args[0]
    first, *more = ERRORS[name]
    if name == "**":
        y = args[1]
        if x < sys.float_info.min or not 2.0**-60 <= abs(y) <= 2.0**64:
            return None
        h, l = log_part(x)
        if not -700 < h * y < 700:
            return None
        ph, pl = two_product(h, y)
        h, l = quick_sum(ph, pl + l * y)
        e, k = exp_part(h, l)
        return bound(e, 2.0**-first * (1 + abs(h)), 0.0, k)
    if name in ("exp", "sinh", "cosh", "expm1") and abs(x) > 700:
        return None
    if name == "exp":
        e, k = exp_part(x, 0.0)
        return bound(e, 2.0**-first, 0.0, k)
    if name == "log":
        return bound(log_part(x), 2.0**-first)
    if name in ("sin", "cos", "tan"):
        s, c, error = sincos_part(x)
        if name == "tan":
            return bound(divide(s, c), 2.0**-first, error * (1 + (s[0] / c[0]) ** 2) * 2)
        return bound(s if name == "sin" else c, 2.0**-first, error)
    if name == "atan":
        if x >= 2.0**60:
            return bound(HALF_PI, 0.0, 2.0**-more[0])
        return bound(atan_part((x, 0.0), ONE), 2.0**-first)
    if name in ("asin", "acos"):
        other = root(multiply(two_sum(1.0, -x), two_sum(1.0, x)))
        if name == "asin":
            return bound(atan_part((x, 0.0), other), 2.0**-first)
        r = atan_part(other, (abs(x), 0.0))
        pi = (2 * HALF_PI[0], 2 * HALF_PI[1])
        return bound(r if x > 0 else add(pi, negate(r)), 2.0**-first)
    if name == "sinh" and x < 1:
        e = expm1_part(x)
        r = add(e, divide(e, add(ONE, e)))
        return bound(r, 2.0**-first, 2.0**-first if x >= more[1] else 0.0, -1)
    if name in ("sinh", "cosh"):
        e, k = exp_part(x, 0.0)
        p = math.ldexp(1.0, -k)
        h, l = divide(ONE, e)
        inverse = (h * p * p, l * p * p)
        if name == "sinh":
            return bound(add(e, negate(inverse)), 2.0**-more[0], 0.0, k - 1)
        return bound(add(e, inverse), 2.0**-first, 0.0, k - 1)
    if name == "tanh":
        e = expm1_part(2 * x)
        r = divide(e, add(e, (2.0, 0.0)))
        return bound(r, 2.0**-first, 2.0**-more[0] if x >= more[1] else 0.0)
    if name in ("asinh", "acosh") and x > 2.0**60:
        return bound(log_part(x, 0.0, 1), 2.0**-first)
    if name == "asinh":
        square = two_product(x, x)
        u = add((x, 0.0), divide(square, add(ONE, root(add(ONE, square)))))
        return bound(log1p_part(u), 2.0**-first)
    if name == "acosh":
        t = two_sum(x, -1.0)
        return bound(log1p_part(add(t, root(multiply(t, add(t, (2.0, 0.0)))))), 2.0**-first)
    if name == "atanh":
        u = divide((2 * x, 0.0), two_sum(1.0, -x))
        return bound(log1p_part(u), 2.0**-first, 0.0, -1)
    if name == "log1p":
        return bound(log1p_part((x, 0.0)), 2.0**-first)
    if name == "expm1":
        return bound(expm1_part(x), 2.0**-first, 2.0**-more[0] if abs(x) >= more[1] else 0.0)
    raise ValueError(name)


def short_value(terms):
    """The value when the error does not change it, or None."""
    h, l, k, e = terms
    low, high = h + (l - e), h + (l + e)
    return math.ldexp(low, k) if low == high else None


# --- The order of the steps ----------------------------------------------------------------------


def prepare(name, args):
    """`(sign, value, args)`: the value when neither computation is needed, or the arguments."""
    if name == "**":
        x, y = args
        sign = -1.0 if x < 0 and y % 2 == 1 else 1.0
        x = abs(x)
        q = exact_power(x, y)
        if q is not None:
            return sign, nearest(q), None
        size = y * log_part(x)[0]
        if size > 746:
            return sign, INF, None
        if size < -800:
            return sign, 0.0, None
        return sign, 1.0 if abs(size) < 2.0**-55 else None, (x, y)
    x = args[0]
    sign = 1.0
    if name in ODD:
        sign, x = math.copysign(1.0, x), abs(x)
        if x < 2.0**-28:
            return sign, x, None
        if name == "tanh" and x > 22:
            return sign, 1.0, None
    if name in ("cos", "cosh"):
        x = abs(x)
        if x < 2.0**-27:
            return sign, 1.0, None
    if name == "exp" and abs(x) < 2.0**-54:
        return sign, 1.0, None
    if name in ("log1p", "expm1") and abs(x) < 2.0**-54:
        return sign, x, None
    if name in ("exp", "sinh", "cosh", "expm1") and abs(x) > 746:
        x = math.copysign(746.0, x)
    return sign, None, (x,)


def by_long(name, args):
    sign, value, rest = prepare(name, args)
    return sign * (long_value(name, rest) if value is None else value)


# --- The arguments -------------------------------------------------------------------------------


def in_domain(name, args):
    """Whether the arguments are finite and are not among the special values of the ADR."""
    x = args[0]
    if not all(map(math.isfinite, args)) or x == 0:
        return False
    if name == "**":
        return x != 1 and args[1] != 0 and (x > 0 or args[1] == int(args[1]))
    return {
        "log": x > 0 and x != 1,
        "asin": abs(x) <= 1,
        "acos": abs(x) < 1,
        "acosh": x > 1,
        "atanh": abs(x) < 1,
        "log1p": x > -1,
    }.get(name, True) and not (name == "asin" and abs(x) == 1)


class Arguments:
    """Random arguments; each kind of each function has its own fixed seed."""

    def __init__(self, name, kind):
        self.random = random.Random(f"{SEED} {name} {kind}")
        self.name, self.kind = name, kind

    def sign(self):
        return self.random.choice([1, -1])

    def power(self, low, high):
        return 2.0 ** self.random.uniform(low, high)

    def wide(self):
        u, half = self.random.uniform, self.random.random() < 0.5
        name = self.name
        if name == "exp":
            return u(-700, 700) if half else self.sign() * self.power(-20, 9)
        if name == "log":
            return self.power(-900, 900) if half else self.power(-3, 3)
        if name in ("sin", "cos", "tan"):
            return self.sign() * self.power(-20, 15)
        if name == "atan":
            return self.sign() * self.power(-20, 20)
        if name in ("asin", "acos"):
            return u(-1, 1)
        if name in ("sinh", "cosh"):
            return self.sign() * self.power(-20, 9)
        if name == "tanh":
            return self.sign() * self.power(-20, 4.4)
        if name == "asinh":
            return self.sign() * self.power(-20, 30)
        if name == "acosh":
            return 1 + self.power(-40, 30)
        if name == "atanh":
            return u(-1, 1) * 2.0 ** -self.random.choice([0, 0, 5, 10])
        if name == "log1p":
            return self.power(-28, 100) if half else -self.power(-28, -0.01)
        return self.sign() * self.power(-28, 9.3)

    def near_zero(self):
        few = self.random.randrange(1, 64) * 2.0 ** -self.random.randrange(20, 58)
        return self.sign() * self.random.choice([self.power(-54, -10), few])

    def near_one(self, sign=None):
        sign = sign or self.sign()
        step = 2.0**-52 if sign > 0 else -(2.0**-53)
        few = self.random.randrange(1, 64) * step
        return 1 + self.random.choice([sign * self.power(-52, -10), few])

    def near(self):
        name = self.name
        if name in ("log", "acosh"):
            return self.near_one(1 if name == "acosh" else None)
        if name in ("exp", "cosh", "cos", "log1p", "expm1"):
            return self.near_zero()
        if name in ("asin", "acos", "atanh"):
            return self.sign() * self.near_one(-1) if self.random.random() < 0.5 else self.near_zero()
        return self.near_zero() if self.random.random() < 0.7 else self.sign() * self.near_one()

    def tie(self):
        """A power that is halfway between two `Double` values."""
        while True:
            y, size = self.random.choice([(2, 27), (2, 27), (3, 18), (4, 13.5), (1.5, 18), (5, 10.8)])
            m = int(self.power(size - 0.5, size)) | 1
            x, value = (m * m, m**3) if y == 1.5 else (m, m**y)
            if value.bit_length() == 54:
                return float(x), float(y)

    def draw(self):
        u, kind = self.random.uniform, self.kind
        if self.name != "**":
            return (self.near() if kind == "near" else self.wide(),)
        if kind == "tie":
            return self.tie()
        if kind == "near":
            few = self.random.randrange(1, 12) / 4
            y = self.random.choice([self.power(-3, 40), few])
            return self.near_one(), self.sign() * y
        if kind == "wide":
            return self.power(-30, 30), u(-22, 22)
        return self.power(-3, 3), u(-20, 20)

    def take(self, count):
        result = []
        while len(result) < count:
            args = self.draw()
            small = self.name != "**" or abs(args[1] * math.log(args[0])) < 700
            if small and in_domain(self.name, args):
                result.append(args)
        return result


def near_half_pi():
    """`Double` values near multiples of `pi / 2`."""
    multiples = [1, 2, 3, 4, 5, 6, 7, 8, 11, 22, 355, 710, 10**5 + 1, 10**9, 10**15 + 1, 3**50]
    with precision(400):
        values = [float(ref_pi() / 2 * n) for n in multiples]
    # The last one is the closest of all `Double` values to a multiple of `pi / 2`.
    return [*values, -values[0], -values[2], 6381956970095103.0 * 2.0**797]


def edges(name):
    """Large arguments, results near the ends of the range, and the examples of the ADR."""
    tiny, least = 5e-324, sys.float_info.min
    both = [tiny, 3 * tiny, least, 1e-300, 1e-10, 2.0**-54, 2.0**-53, 2.0**-29, 2.0**-28]
    both += [2.0**-27, 2.0**-26, 0.1, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 10.0, 100.0, 709.0]
    both += [710.0, 745.0, 746.0, 747.0, 1e10, 1e22, 1e60, 1e154, 1e200, 1e300, MAX]
    both += [1 - 2.0**-53, 1 - 2.0**-30, 1 + 2.0**-52, 1 + 2.0**-30]
    values = [s * x for x in both for s in (1, -1)]
    if name in ("exp", "expm1", "sinh", "cosh"):
        values += [709.782712893384, 709.7827128933841, 710.4758600739439, 710.475860073944]
        values += [-708.5, -720.25, -740.0, -744.0, -745.1332191019411, -745.1332191019412]
        values += [49.46559699613996, 700.5, 699.5, -699.5, -36.9, -37.6, 0.0053, 0.0055]
    if name in ("sin", "cos", "tan"):
        values += near_half_pi() + [3e4, 29999.5, 2.0**53, 1e5, 1e16, 2.0**1023]
    if name == "atan":
        values += [2.0**60, 2.0**59, 0.9999, 1.0001]
    if name == "asinh":
        values += [-8.763152437036118e59, 2.0**60, 2.0**61]
    return [(x,) for x in values]


def power_edges():
    pairs = [(3, 2), (2, 0.5), (4, 0.5), (10, 2), (10, 22), (10, 23), (10, 300), (10, -300)]
    pairs += [(10, 308.2), (10, 308.3), (10, -308), (10, -320), (10, -323.5), (10, -324), (7, 400)]
    pairs += [(2, 1023), (2, 1024), (2, -1022), (2, -1074), (2, -1075), (2, -1074.5), (0.5, 1074)]
    pairs += [(3, -678), (3, -679.5), (1.5, 1750), (1.5, 1751), (0.75, 2590), (0.7, 2080.3)]
    pairs += [(119428835, 2), (220933, 3), (3 * 2.0**-540, 2), (5 * 2.0**-538, 2), (1e-320, 0.5)]
    pairs += [(1 - 2.0**-53, 0.5), (1 + 2.0**-52, 2.5), (1 + 2.0**-52, 2.0**55), (1 - 2.0**-53, 1e18)]
    pairs += [(1 + 2.0**-52, 1e300), (1 - 2.0**-53, 1e300), (MAX, 1), (MAX, 1.1), (MAX, -1), (5e-324, 1)]
    pairs += [(5e-324, 0.5), (5e-324, -0.9), (5e-324, 2), (2, 5e-324), (3, 2.0**-61), (3, 2.0**-53)]
    pairs += [(3, 2.0**-54), (0.3, 2.0**-54), (9, 1.5), (81, 0.25), (81, 0.75), (2.25, -0.5), (0.1, 3)]
    negative = [(-2, 3), (-2, 2), (-3, 2), (-3, 5), (-10, 23), (-0.1, 7), (-1, 5), (-1, 1e300)]
    negative += [(-1.5, -3), (-7, -4), (-MAX, 3), (-1e-200, 3), (-3.7, 101), (-3.7, 100)]
    return [(float(x), float(y)) for x, y in pairs + negative]


# --- The tables of `Prelude.hs` ------------------------------------------------------------------

PRELUDE = Path(__file__).parent.parent / "languages/haskell/lib/Prelude.hs"
FIRST = "-- Written by scripts/check-float-functions.py tables (ADR 0181).\n"
LAST = "-- The end of the tables.\n"


def haskell(x):
    """A literal of `x` that Haskell reads as the same `Double`."""
    digits, _, power = repr(abs(x)).partition("e")
    text = digits if "." in digits else digits + ".0"
    text += f"e{int(power)}" if power else ""
    assert float(text) == abs(x)
    return f"({'-' if x < 0 else ''}{text})" if x < 0 else text


def packed(numbers, width):
    """The numbers in digits of 6 bits, the greatest first, as a primitive literal of Haskell."""
    digits = (n >> 6 * k & 63 for n in numbers for k in reversed(range(width)))
    text = "".join("?" if d == 63 else chr(64 + d) for d in digits)
    lines = [text[i : i + 88].replace("\\", "\\\\") for i in range(0, len(text), 88)]
    return '"' + "\\\n  \\".join(lines) + '"#'


def tables():
    texts = {
        "exp": ("2^(i / 64)", EXP_TABLE),
        "sin": ("sin (i * pi / 128)", SIN_TABLE),
        "atan": ("atan (i / 64)", ATAN_TABLE),
        "log": ("A number r near 128 / (i + 90.5), and - log r", list(LOG_TABLE.values())),
    }
    text = FIRST
    for name, (what, rows) in texts.items():
        numbers = [bits(x) for row in rows for x in row]
        text += f"\n-- {what}, as {len(rows[0])} Doubles for each i.\n"
        text += f"prim'{name}Table :: Packed\nprim'{name}Table =\n  {packed(numbers, 11)}\n"
    text += "\n-- The words of 32 bits of 2 / pi, below the point.\n"
    text += f"prim'twoOverPi :: Packed\nprim'twoOverPi =\n  {packed(TWO_OVER_PI, 6)}\n"
    polynomials = {
        "exp": EXP_POLY,
        "expm1": EXPM1_POLY,
        "log": LOG_POLY,
        "sin": SIN_POLY,
        "cos": COS_POLY,
        "atan": ATAN_POLY,
    }
    for name, numbers in polynomials.items():
        body = haskell(numbers[-1])
        for c in numbers[-2::-1]:
            body = f"{haskell(c)} + z * ({body})"
        text += f"\nprim'{name}Poly :: Double -> Double\nprim'{name}Poly !z = {body}\n"
    constants = {
        "expStep1": EXP_STEP_1,
        "expStep2": EXP_STEP_2,
        "expInverse": EXP_INVERSE,
        "ln2High": LN2_1,
        "ln2Low": LN2_2,
        "sinStep1": SIN_STEP_1,
        "sinStep2": SIN_STEP_2,
        "sinStep3": SIN_STEP_3,
        "sinInverse": SIN_INVERSE,
        "halfPiHigh": HALF_PI[0],
        "halfPiLow": HALF_PI[1],
        **{f"error{n}": 2.0**-n for n in (59, 61, 62, 63, 64, 65, 100, 122)},
    }
    for name, value in constants.items():
        text += f"\nprim'{name} :: Double\nprim'{name} = {haskell(value)}\n"
    text += "\n-- pi * 2^1344 and ln 2 * 2^320, within a few units.\nprim'piBits, prim'ln2Bits :: Integer\n"
    text += f"prim'piBits = {long_pi(1344)}\nprim'ln2Bits = {long_ln2(320)}\n"
    return text + "\n" + LAST


# --- The commands --------------------------------------------------------------------------------


def write_vectors(name):
    """The lines of one function."""
    if name == "**":
        groups = [power_edges()]
        groups += [Arguments(name, f"vectors {k}") for k in ("general", "wide", "near", "tie")]
    else:
        groups = [edges(name), Arguments(name, "vectors wide"), Arguments(name, "vectors near")]
    chosen = []
    for group in groups:
        if isinstance(group, Arguments):
            group.kind = group.kind.removeprefix("vectors ")
            group = group.take(40)
        chosen += [args for args in group if in_domain(name, args)]
    # Arguments for which the short computation does not decide the value.
    source, long_count = Arguments(name, "vectors long"), 0
    source.kind = "wide"
    while long_count < 8:
        args = source.take(1)[0]
        _, value, rest = prepare(name, args)
        if value is None and (terms := short_terms(name, rest)) and short_value(terms) is None:
            chosen.append(args)
            long_count += 1
    lines = []
    for args in dict.fromkeys(chosen):
        value = reference(name, args)
        assert bits(value) == bits(reference(name, args, 2 * DIGITS)), (name, args)
        lines.append(" ".join([name, *(f"{bits(v):016x}" for v in (*args, value))]))
    assert len(lines) >= 100, (name, len(lines))
    return lines


HEADER = f"""\
# The nearest Double of the Floating functions (ADR 0181, A2).
#
# Written by: scripts/check-float-functions.py vectors
# Version of the format: 1
# Python {sys.version.split()[0]}, libmpdec {LIBMPDEC}, seed {SEED}
# Method: decimal alone, {DIGITS} digits, rounded once to binary64, ties to even. The same value
#   came out with {2 * DIGITS} digits. Halfway results of ** were confirmed with exact integers.
#
# Each line is a function, one argument (two for **), and the result, as the bits of a Double.
# The last 8 lines of a function need the long computation. No line has an infinity or a NaN as
# an argument, or one of the special values of the ADR.
"""


def vectors(jobs):
    with Pool(jobs) as pool:
        groups = pool.map(write_vectors, FUNCTIONS, chunksize=1)
    print(HEADER + "\n".join(line for group in groups for line in group))
    return True


def check_long(job):
    """Compares the long computation with `decimal`."""
    name, kind, count = job
    args = Arguments(name, kind).take(count) if kind != "edges" else (
        power_edges() if name == "**" else [a for a in edges(name) if in_domain(name, a)]
    )
    bad = [a for a in args if bits(by_long(name, a)) != bits(reference(name, a))]
    return not bad, f"{name:6} {kind:8} long = decimal: {len(args)} values, {len(bad)} differ {bad[:2]}"


def check_short(job):
    """Compares the short computation with the long one, and measures its error."""
    name, kind, count = job
    slow = tried = 0
    worst, bad = 0.0, []
    limit = {("**", "wide"): 6.0}.get((name, kind), 1.5)
    for args in Arguments(name, f"{kind}").take(count):
        _, value, rest = prepare(name, args)
        if value is not None:
            continue
        terms = short_terms(name, rest)
        if terms is None:
            slow += 1
            continue
        tried += 1
        short = short_value(terms)
        slow += short is None
        if short is not None and bits(short) != bits(long_value(name, rest)):
            bad.append(args)
        h, l, k, e = terms
        v, s, _ = long_terms(name, rest, 320)
        true = scaled(v, s + k)
        worst = max(worst, float(abs(Fraction(h) + Fraction(l) - true) / Fraction(e)))
    rate = 100 * slow / count
    wide = kind in ("wide", "general")
    good = not bad and worst <= 0.5 and (not wide or rate <= limit)
    text = f"short = long: {tried} values, {len(bad)} differ {bad[:2]}"
    return good, f"{name:6} {kind:8} {text}, error / bound {worst:.3f}, to the long one {rate:.3f}%"


def check_file(name):
    """Compares the file of `vectors` with the long and the short computation."""
    lines = [line.split() for line in VECTORS.read_text().splitlines() if line[:1] != "#"]
    rows = [[of_bits(int(v, 16)) for v in line[1:]] for line in lines if line[0] == name]
    bad, slow = [], 0
    for *args, value in rows:
        _, known, rest = prepare(name, args)
        terms = short_terms(name, rest) if known is None else None
        short = short_value(terms) if terms else None
        slow += known is None and short is None
        sign = prepare(name, args)[0]
        wrong = short is not None and bits(sign * short) != bits(value)
        if wrong or bits(by_long(name, args)) != bits(value):
            bad.append(args)
    good = not bad and len(rows) >= 100 and slow >= 5
    return good, f"{name:6} file: {len(rows)} lines, {len(bad)} differ {bad[:2]}, {slow} long"


def check_errors(name):
    """Compares the bounds of the error with those in the definition in `Prelude.hs`."""
    head = "prim'powerFromLog" if name == "**" else f"prim'{name}"
    body = re.search(rf"^{head} !.*\n(?:(?:{head} |[ \n]).*\n?)*", PRELUDE.read_text(), re.M)[0]
    found = {int(n) for n in re.findall(r"prim'error(\d+)", body)}
    found |= {float(x) for x in re.findall(r">= (0\.00\d+)", body)}
    return found == set(ERRORS[name]), f"{name:6} bounds in Prelude.hs: {sorted(found)}"


def run(job):
    return job[0](job[1])


def check(names, jobs):
    todo = []
    for name in names:
        kinds = ["general", "wide", "near", "tie"] if name == "**" else ["wide", "near"]
        sizes = {"general": (4000, 30000), "wide": (4000, 30000), "near": (2000, 12000)}
        if name != "**":
            sizes["wide"] = (8000, 60000)
        sizes["tie"] = (2000, 0)
        todo += [(check_errors, name), (check_file, name), (check_long, (name, "edges", 0))]
        todo += [(check_long, (name, kind, sizes[kind][0])) for kind in kinds]
        todo += [(check_short, (name, kind, sizes[kind][1])) for kind in kinds if sizes[kind][1]]
    results = [tables() in PRELUDE.read_text()]
    print("ok  " if results[0] else "FAIL", "the tables of Prelude.hs")
    with Pool(jobs) as pool:
        for good, text in pool.imap(run, todo):
            print("ok  " if good else "FAIL", text, flush=True)
            results.append(good)
    print(f"{sum(results)} of {len(results)} checks hold")
    return all(results)


def main():
    parser = argparse.ArgumentParser(description="Checks the functions of ADR 0181.")
    parser.add_argument("command", choices=["vectors", "tables", "check"])
    parser.add_argument("functions", nargs="*", metavar="FUNCTION")
    parser.add_argument("--jobs", type=int, default=2)
    options = parser.parse_args()
    if unknown := set(options.functions) - set(FUNCTIONS):
        parser.error(f"unknown functions: {' '.join(sorted(unknown))}")
    if options.command == "vectors":
        return vectors(options.jobs)
    if options.command == "tables":
        print(tables(), end="")
        return True
    return check(options.functions or FUNCTIONS, options.jobs)


if __name__ == "__main__":
    sys.exit(0 if main() else 1)
