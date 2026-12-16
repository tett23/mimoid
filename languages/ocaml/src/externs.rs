//! The table of the `external`s of the embedded standard library (ADR 0064).
//!
//! An `external` is looked up by the first string of its declaration (`"%identity"`,
//! `"caml_string_length"`). An entry builds the body of the function the `external` lowers to
//! from mimoid operations: a `%` primitive follows the OCaml compiler (`lambda/translprim.ml`),
//! a `caml_` primitive follows its C implementation in ocaml/ocaml `runtime/`. The parameters
//! of the function are variables, so a builder may use an argument more than once. An
//! `external` without an entry is an `unsupported external` where it is called (`I3`). The
//! groups follow the order of the ADR.

use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp};
use mimoid_lang_common::ir::{
    Fresh, bool_lit, call_closure, case_expr, ctor_hash, float_lit, if_else, int, let_in, make_con,
    prim, rt_putstr, str_lit, throw_expr, unit, var, while_loop,
};

/// Builds the body of an `external` from its parameters.
pub(crate) type Builder = fn(&mut Fresh, &[FrontendExpr]) -> FrontendExpr;

const TAG_NIL: u32 = 100;
const TAG_CONS: u32 = 101;
const TAG_TUPLE2: u32 = 104;
const TAG_TUPLE4: u32 = 106;

/// The exceptions the OCaml compiler defines (ocaml/ocaml `typing/predef.ml`): the name and
/// the arity. An exception whose argument is a tuple has one field, the tuple.
pub(crate) const PREDEF_EXCEPTIONS: &[(&str, usize)] = &[
    ("Out_of_memory", 0),
    ("Sys_error", 1),
    ("Failure", 1),
    ("Invalid_argument", 1),
    ("End_of_file", 0),
    ("Division_by_zero", 0),
    ("Not_found", 0),
    ("Match_failure", 1),
    ("Stack_overflow", 0),
    ("Sys_blocked_io", 0),
    ("Assert_failure", 1),
    ("Undefined_recursive_module", 1),
];

/// The symbol, tag and arity of the predefined exception `name`.
pub(crate) fn predef_exception(name: &str) -> Option<(String, u32, usize)> {
    PREDEF_EXCEPTIONS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(n, arity)| ((*n).to_owned(), ctor_hash(n), *arity))
}

/// `raise (<name> <args>)` for a predefined exception.
fn raise_predef(name: &str, args: Vec<FrontendExpr>) -> FrontendExpr {
    throw_expr(make_con(ctor_hash(name), name, args))
}

fn invalid_arg(msg: &str) -> FrontendExpr {
    raise_predef("Invalid_argument", vec![str_lit(msg)])
}

fn failure(msg: &str) -> FrontendExpr {
    raise_predef("Failure", vec![str_lit(msg)])
}

/// Whether the primitive `name` has an entry.
pub(crate) fn is_tabled(name: &str) -> bool {
    lookup(name).is_some()
}

fn a(args: &[FrontendExpr], i: usize) -> FrontendExpr {
    args.get(i).cloned().unwrap_or_else(unit)
}

fn p1(op: PrimOp, x: FrontendExpr) -> FrontendExpr {
    prim(op, vec![x])
}

fn p2(op: PrimOp, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    prim(op, vec![x, y])
}

fn not(x: FrontendExpr) -> FrontendExpr {
    if_else(x, bool_lit(false), bool_lit(true))
}

fn or(x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    if_else(x, bool_lit(true), y)
}

fn get(cell: &str) -> FrontendExpr {
    p1(PrimOp::RefGet, var(cell))
}

fn set(cell: &str, v: FrontendExpr) -> FrontendExpr {
    p2(PrimOp::RefSet, var(cell), v)
}

/// `e1; e2; ...; last`.
fn seq(f: &mut Fresh, es: Vec<FrontendExpr>, last: FrontendExpr) -> FrontendExpr {
    es.into_iter().rev().fold(last, |acc, e| {
        let n = f.fresh("_s");
        let_in(n, e, acc)
    })
}

/// Bind `e` to a fresh name and build the body from it.
fn bind(
    f: &mut Fresh,
    e: FrontendExpr,
    body: impl FnOnce(&mut Fresh, &str) -> FrontendExpr,
) -> FrontendExpr {
    let n = f.fresh("_x");
    let b = body(f, &n);
    let_in(n.clone(), e, b)
}

/// A fresh mutable cell with `init`.
fn cell(
    f: &mut Fresh,
    init: FrontendExpr,
    body: impl FnOnce(&mut Fresh, &str) -> FrontendExpr,
) -> FrontendExpr {
    bind(f, p1(PrimOp::RefNew, init), body)
}

/// `for i = lo to hi - 1 do body i done`.
fn for_up(
    f: &mut Fresh,
    lo: FrontendExpr,
    hi: FrontendExpr,
    body: impl FnOnce(&mut Fresh, FrontendExpr) -> FrontendExpr,
) -> FrontendExpr {
    cell(f, lo, |f, i| {
        let step = body(f, get(i));
        let inc = set(i, p2(PrimOp::Add, get(i), int(1)));
        let loop_body = seq(f, vec![step], inc);
        let l = while_loop(p2(PrimOp::Lt, get(i), hi), loop_body);
        seq(f, vec![l], unit())
    })
}

/// `body` after checking `0 <= i <= len - width`, else `Invalid_argument "index out of bounds"`.
fn checked_range(i: FrontendExpr, len: FrontendExpr, width: usize, body: FrontendExpr) -> FrontendExpr {
    let oob = if width == 1 {
        or(p2(PrimOp::Lt, i.clone(), int(0)), p2(PrimOp::Ge, i, len))
    } else {
        or(
            p2(PrimOp::Lt, i.clone(), int(0)),
            p2(PrimOp::Gt, i, p2(PrimOp::Sub, len, int(width as i64))),
        )
    };
    if_else(oob, invalid_arg("index out of bounds"), body)
}

/// `body` after checking `0 <= i < len`, else `Invalid_argument "index out of bounds"`.
fn checked(i: FrontendExpr, len: FrontendExpr, body: FrontendExpr) -> FrontendExpr {
    checked_range(i, len, 1, body)
}

/// Location primitive: standalone (`__LOC__`, `__POS__`) or paired with its argument (`__LOC_OF__`).
fn loc_value(val: FrontendExpr, x: &[FrontendExpr]) -> FrontendExpr {
    if x.is_empty() {
        val
    } else {
        make_con(TAG_TUPLE2, "_Tuple2", vec![val, a(x, 0)])
    }
}

/// Byte-swap the lowest `nbytes` bytes of `x`; 4-byte swaps wrap as signed `int32`.
fn bswap_bytes(f: &mut Fresh, x: FrontendExpr, nbytes: usize) -> FrontendExpr {
    bind(f, x, |_, v| {
        let mut acc: Option<FrontendExpr> = None;
        for k in 0..nbytes {
            let shifted_down = if k == 0 {
                var(v)
            } else {
                p2(PrimOp::LShr, var(v), int((k * 8) as i64))
            };
            let byte_k = p2(PrimOp::BitAnd, shifted_down, int(0xff));
            let dst_shift = (nbytes - 1 - k) * 8;
            let part = if dst_shift == 0 {
                byte_k
            } else {
                p2(PrimOp::Shl, byte_k, int(dst_shift as i64))
            };
            acc = Some(match acc {
                None => part,
                Some(cur) => p2(PrimOp::BitOr, cur, part),
            });
        }
        let res = acc.unwrap_or_else(|| int(0));
        if nbytes == 4 { wrap(res, 32) } else { res }
    })
}

/// Little-endian multi-byte read of `nbytes` bytes from `bytes`/`string` at `idx`.
fn bytes_get_le(f: &mut Fresh, x: &[FrontendExpr], nbytes: usize, safe: bool) -> FrontendExpr {
    bind(f, a(x, 0), |f, b| {
        bind(f, a(x, 1), |_, i| {
            let mut acc: Option<FrontendExpr> = None;
            for k in 0..nbytes {
                let idx = if k == 0 {
                    var(i)
                } else {
                    p2(PrimOp::Add, var(i), int(k as i64))
                };
                let byte_k = p2(PrimOp::BytesGet, var(b), idx);
                let part = if k == 0 {
                    byte_k
                } else {
                    p2(PrimOp::Shl, byte_k, int((k * 8) as i64))
                };
                acc = Some(match acc {
                    None => part,
                    Some(cur) => p2(PrimOp::BitOr, cur, part),
                });
            }
            let val = acc.unwrap_or_else(|| int(0));
            let val = if nbytes == 4 { wrap(val, 32) } else { val };
            if safe {
                checked_range(var(i), p1(PrimOp::BytesLen, var(b)), nbytes, val)
            } else {
                val
            }
        })
    })
}

/// Little-endian multi-byte write of `nbytes` bytes into `bytes`/`string` at `idx`.
fn bytes_set_le(f: &mut Fresh, x: &[FrontendExpr], nbytes: usize, safe: bool) -> FrontendExpr {
    bind(f, a(x, 0), |f, b| {
        bind(f, a(x, 1), |f, i| {
            bind(f, a(x, 2), |f, v| {
                let writes: Vec<FrontendExpr> = (0..nbytes)
                    .map(|k| {
                        let idx = if k == 0 {
                            var(i)
                        } else {
                            p2(PrimOp::Add, var(i), int(k as i64))
                        };
                        let byte_k = if k == 0 {
                            p2(PrimOp::BitAnd, var(v), int(0xff))
                        } else {
                            p2(
                                PrimOp::BitAnd,
                                p2(PrimOp::LShr, var(v), int((k * 8) as i64)),
                                int(0xff),
                            )
                        };
                        prim(PrimOp::BytesSet, vec![var(b), idx, byte_k])
                    })
                    .collect();
                let write_seq = seq(f, writes, unit());
                if safe {
                    checked_range(var(i), p1(PrimOp::BytesLen, var(b)), nbytes, write_seq)
                } else {
                    write_seq
                }
            })
        })
    })
}

/// Field `idx` of a pair.
fn pair_field(f: &mut Fresh, x: FrontendExpr, idx: usize) -> FrontendExpr {
    let binds = vec![f.fresh("_p"), f.fresh("_p")];
    let body = var(&binds[idx]);
    case_expr(
        x,
        vec![FrontendAlt {
            tag: TAG_TUPLE2,
            ctor_name: "_Tuple2".to_owned(),
            bindings: binds,
            body,
        }],
        None,
    )
}

/// `-1`, `0` or `1` as `x` is less than, equal to or greater than `y` under `lt` and `gt`.
fn compare_with(x: FrontendExpr, y: FrontendExpr, lt: PrimOp, gt: PrimOp) -> FrontendExpr {
    if_else(
        p2(lt, x.clone(), y.clone()),
        int(-1),
        if_else(p2(gt, x, y), int(1), int(0)),
    )
}

/// Integer division and remainder: `Division_by_zero` for a zero divisor (OCaml raises it
/// where Wasm would trap).
fn div_checked(x: FrontendExpr, y: FrontendExpr, op: PrimOp) -> FrontendExpr {
    if_else(
        p2(PrimOp::Eq, y.clone(), int(0)),
        raise_predef("Division_by_zero", Vec::new()),
        p2(op, x, y),
    )
}

/// `x` reduced to the signed integers of `bits` bits (two's complement wrap around).
fn wrap(x: FrontendExpr, bits: u32) -> FrontendExpr {
    let sh = int(i64::from(64 - bits));
    p2(PrimOp::AShr, p2(PrimOp::Shl, x, sh.clone()), sh)
}

/// A one-byte string holding `c`.
fn byte_string(f: &mut Fresh, c: FrontendExpr) -> FrontendExpr {
    bind(f, p1(PrimOp::BytesNew, int(1)), |f, b| {
        let s = prim(PrimOp::BytesSet, vec![var(b), int(0), c]);
        seq(f, vec![s], var(b))
    })
}

/// Write `s` to the standard output (ADR 0018). The standard error has no host effect of its
/// own and goes to the same place, as the name-matched `Printf.eprintf` does.
fn put(f: &mut Fresh, s: FrontendExpr) -> FrontendExpr {
    seq(f, vec![rt_putstr(s)], unit())
}

/// Copy `len` bytes from `src` at `sofs` to `dst` at `dofs`, first byte first.
fn blit_bytes(f: &mut Fresh, x: &[FrontendExpr]) -> FrontendExpr {
    let (src, sofs, dst, dofs, len) = (a(x, 0), a(x, 1), a(x, 2), a(x, 3), a(x, 4));
    for_up(f, int(0), len, move |_, i| {
        prim(
            PrimOp::BytesSet,
            vec![
                dst,
                p2(PrimOp::Add, dofs, i.clone()),
                p2(PrimOp::BytesGet, src, p2(PrimOp::Add, sofs, i)),
            ],
        )
    })
}

/// `caml_blit_bytes`, `caml_blit_string` (`runtime/str.c`): copy `len` bytes from `src` at
/// `sofs` to `dst` at `dofs`, last byte first when the source starts before the destination,
/// as `memmove` does for overlapping ranges.
fn blit_bytes_move(f: &mut Fresh, x: &[FrontendExpr]) -> FrontendExpr {
    let (src, sofs, dst, dofs, len) = (a(x, 0), a(x, 1), a(x, 2), a(x, 3), a(x, 4));
    let backward = cell(f, p2(PrimOp::Sub, len.clone(), int(1)), |f, i| {
        let step = prim(
            PrimOp::BytesSet,
            vec![
                dst.clone(),
                p2(PrimOp::Add, dofs.clone(), get(i)),
                p2(
                    PrimOp::BytesGet,
                    src.clone(),
                    p2(PrimOp::Add, sofs.clone(), get(i)),
                ),
            ],
        );
        let dec = set(i, p2(PrimOp::Sub, get(i), int(1)));
        let body = seq(f, vec![step], dec);
        let l = while_loop(p2(PrimOp::Ge, get(i), int(0)), body);
        seq(f, vec![l], unit())
    });
    let forward = blit_bytes(f, x);
    if_else(
        p2(PrimOp::Lt, sofs.clone(), dofs.clone()),
        backward,
        forward,
    )
}

/// `caml_array_blit` (`runtime/array.c`), with the copy direction chosen as `memmove` does.
fn blit_array(f: &mut Fresh, x: &[FrontendExpr]) -> FrontendExpr {
    let (src, sofs, dst, dofs, len) = (a(x, 0), a(x, 1), a(x, 2), a(x, 3), a(x, 4));
    let forward = {
        let (src, sofs, dst, dofs) = (src.clone(), sofs.clone(), dst.clone(), dofs.clone());
        for_up(f, int(0), len.clone(), move |_, i| {
            prim(
                PrimOp::ArraySet,
                vec![
                    dst,
                    p2(PrimOp::Add, dofs, i.clone()),
                    p2(PrimOp::ArrayGet, src, p2(PrimOp::Add, sofs, i)),
                ],
            )
        })
    };
    let backward = cell(f, p2(PrimOp::Sub, len, int(1)), |f, i| {
        let step = prim(
            PrimOp::ArraySet,
            vec![
                dst.clone(),
                p2(PrimOp::Add, dofs.clone(), get(i)),
                p2(
                    PrimOp::ArrayGet,
                    src.clone(),
                    p2(PrimOp::Add, sofs.clone(), get(i)),
                ),
            ],
        );
        let dec = set(i, p2(PrimOp::Sub, get(i), int(1)));
        let body = seq(f, vec![step], dec);
        let l = while_loop(p2(PrimOp::Ge, get(i), int(0)), body);
        seq(f, vec![l], unit())
    });
    if_else(p2(PrimOp::Lt, sofs, dofs), backward, forward)
}

/// A copy of `len` elements of array `src` from `ofs`.
fn array_sub(
    f: &mut Fresh,
    src: FrontendExpr,
    ofs: FrontendExpr,
    len: FrontendExpr,
) -> FrontendExpr {
    bind(f, p2(PrimOp::ArrayNew, len.clone(), int(0)), |f, out| {
        let fill = for_up(f, int(0), len, |_, i| {
            prim(
                PrimOp::ArraySet,
                vec![
                    var(out),
                    i.clone(),
                    p2(PrimOp::ArrayGet, src, p2(PrimOp::Add, ofs, i)),
                ],
            )
        });
        seq(f, vec![fill], var(out))
    })
}

/// `caml_string_compare` (`runtime/str.c`): the byte-wise order, then the shorter first.
fn compare_strings(f: &mut Fresh, x: &[FrontendExpr]) -> FrontendExpr {
    let (s, t) = (a(x, 0), a(x, 1));
    bind(f, p1(PrimOp::StrLen, s.clone()), |f, ls| {
        bind(f, p1(PrimOp::StrLen, t.clone()), |f, lt| {
            cell(f, int(0), |f, i| {
                cell(f, int(0), |f, r| {
                    let n = if_else(p2(PrimOp::Lt, var(ls), var(lt)), var(ls), var(lt));
                    let cs = p2(PrimOp::BytesGet, s.clone(), get(i));
                    let ct = p2(PrimOp::BytesGet, t.clone(), get(i));
                    let step = bind(f, cs, |f, cs| {
                        bind(f, ct, |f, ct| {
                            let inc = set(i, p2(PrimOp::Add, get(i), int(1)));
                            let cmp =
                                set(r, compare_with(var(cs), var(ct), PrimOp::Lt, PrimOp::Gt));
                            seq(f, vec![cmp], inc)
                        })
                    });
                    let cond = if_else(
                        p2(PrimOp::Eq, get(r), int(0)),
                        p2(PrimOp::Lt, get(i), n),
                        bool_lit(false),
                    );
                    let l = while_loop(cond, step);
                    let result = if_else(
                        p2(PrimOp::Eq, get(r), int(0)),
                        compare_with(var(ls), var(lt), PrimOp::Lt, PrimOp::Gt),
                        get(r),
                    );
                    seq(f, vec![l], result)
                })
            })
        })
    })
}

/// `caml_int_of_string` (`runtime/ints.c` `parse_intnat`): an optional sign, an optional
/// `0x`, `0o`, `0b` or `0u` prefix and digits with `_`; anything else is `Failure
/// "int_of_string"`.
fn int_of_string(f: &mut Fresh, x: &[FrontendExpr]) -> FrontendExpr {
    let s = a(x, 0);
    let fail = failure("int_of_string");
    bind(f, p1(PrimOp::StrLen, s.clone()), |f, len| {
        cell(f, int(0), |f, i| {
            cell(f, int(1), |f, sign| {
                cell(f, int(10), |f, base| {
                    cell(f, int(0), |f, acc| {
                        cell(f, int(0), |f, digits| {
                            let byte = |k: FrontendExpr| p2(PrimOp::BytesGet, s.clone(), k);
                            let at_i = byte(get(i));
                            let sign_step = if_else(
                                p2(PrimOp::Lt, get(i), var(len)),
                                if_else(
                                    p2(PrimOp::Eq, at_i.clone(), int(i64::from(b'-'))),
                                    seq(
                                        f,
                                        vec![set(sign, int(-1))],
                                        set(i, p2(PrimOp::Add, get(i), int(1))),
                                    ),
                                    if_else(
                                        p2(PrimOp::Eq, at_i.clone(), int(i64::from(b'+'))),
                                        set(i, p2(PrimOp::Add, get(i), int(1))),
                                        unit(),
                                    ),
                                ),
                                unit(),
                            );
                            let next = byte(p2(PrimOp::Add, get(i), int(1)));
                            let prefix = |c: u8, b: i64| {
                                (
                                    or(
                                        p2(PrimOp::Eq, next.clone(), int(i64::from(c))),
                                        p2(
                                            PrimOp::Eq,
                                            next.clone(),
                                            int(i64::from(c.to_ascii_uppercase())),
                                        ),
                                    ),
                                    b,
                                )
                            };
                            let prefixes = [
                                prefix(b'x', 16),
                                prefix(b'o', 8),
                                prefix(b'b', 2),
                                prefix(b'u', 10),
                            ];
                            let mut base_step = unit();
                            for (cond, b) in prefixes.into_iter().rev() {
                                let take = seq(
                                    f,
                                    vec![set(base, int(b))],
                                    set(i, p2(PrimOp::Add, get(i), int(2))),
                                );
                                base_step = if_else(cond, take, base_step);
                            }
                            let base_step = if_else(
                                if_else(
                                    p2(PrimOp::Lt, p2(PrimOp::Add, get(i), int(1)), var(len)),
                                    p2(PrimOp::Eq, at_i.clone(), int(i64::from(b'0'))),
                                    bool_lit(false),
                                ),
                                base_step,
                                unit(),
                            );
                            // The value of a digit, or 99 for a byte that is not one.
                            let digit = bind(f, at_i, |_, c| {
                                let c = var(c);
                                let in_range = |lo: u8, hi: u8| {
                                    if_else(
                                        p2(PrimOp::Ge, c.clone(), int(i64::from(lo))),
                                        p2(PrimOp::Le, c.clone(), int(i64::from(hi))),
                                        bool_lit(false),
                                    )
                                };
                                if_else(
                                    in_range(b'0', b'9'),
                                    p2(PrimOp::Sub, c.clone(), int(i64::from(b'0'))),
                                    if_else(
                                        in_range(b'a', b'f'),
                                        p2(PrimOp::Sub, c.clone(), int(i64::from(b'a') - 10)),
                                        if_else(
                                            in_range(b'A', b'F'),
                                            p2(PrimOp::Sub, c.clone(), int(i64::from(b'A') - 10)),
                                            if_else(
                                                p2(PrimOp::Eq, c, int(i64::from(b'_'))),
                                                int(-1),
                                                int(99),
                                            ),
                                        ),
                                    ),
                                )
                            });
                            let step = bind(f, digit, |f, d| {
                                let inc = set(i, p2(PrimOp::Add, get(i), int(1)));
                                let use_digit = if_else(
                                    p2(PrimOp::Eq, var(d), int(-1)),
                                    unit(),
                                    if_else(
                                        p2(PrimOp::Lt, var(d), get(base)),
                                        seq(
                                            f,
                                            vec![set(
                                                acc,
                                                p2(
                                                    PrimOp::Add,
                                                    p2(PrimOp::Mul, get(acc), get(base)),
                                                    var(d),
                                                ),
                                            )],
                                            set(digits, p2(PrimOp::Add, get(digits), int(1))),
                                        ),
                                        fail.clone(),
                                    ),
                                );
                                seq(f, vec![use_digit], inc)
                            });
                            let l = while_loop(p2(PrimOp::Lt, get(i), var(len)), step);
                            let result = if_else(
                                p2(PrimOp::Eq, get(digits), int(0)),
                                fail.clone(),
                                p2(PrimOp::Mul, get(sign), get(acc)),
                            );
                            seq(f, vec![sign_step, base_step, l], result)
                        })
                    })
                })
            })
        })
    })
}

/// The digits of `n` read as an unsigned 64-bit number in base `base` (2 to 16).
fn int_in_base(f: &mut Fresh, n: FrontendExpr, base: i64, upper: bool) -> FrontendExpr {
    let digits: &'static str = if upper {
        "0123456789ABCDEF"
    } else {
        "0123456789abcdef"
    };
    cell(f, n, |f, v| {
        cell(f, str_lit(""), |f, out| {
            cell(f, bool_lit(true), |f, first| {
                let d = p2(PrimOp::UMod, get(v), int(base));
                let ch = p2(PrimOp::BytesGet, str_lit(digits), d);
                let step = bind(f, ch, |f, ch| {
                    let one = byte_string(f, var(ch));
                    let push = set(out, p2(PrimOp::Append, one, get(out)));
                    let shift = set(v, p2(PrimOp::UDiv, get(v), int(base)));
                    seq(f, vec![set(first, bool_lit(false)), push], shift)
                });
                let l = while_loop(or(get(first), p2(PrimOp::Ne, get(v), int(0))), step);
                seq(f, vec![l], get(out))
            })
        })
    })
}

/// `caml_format_int` (`runtime/ints.c`): the conversions `%d`, `%i`, `%u`, `%x`, `%X` and
/// `%o` without flags or width. Another format is `Invalid_argument "format_int"`.
fn format_int(f: &mut Fresh, x: &[FrontendExpr]) -> FrontendExpr {
    let (fmt, n) = (a(x, 0), a(x, 1));
    let is = |s: &str| p2(PrimOp::StrEq, fmt.clone(), str_lit(s));
    let hex = int_in_base(f, n.clone(), 16, false);
    let hex_up = int_in_base(f, n.clone(), 16, true);
    let oct = int_in_base(f, n.clone(), 8, false);
    let dec = p1(PrimOp::IntToStr, n.clone());
    let unsigned = if_else(
        p2(PrimOp::Lt, n.clone(), int(0)),
        int_in_base(f, n, 10, false),
        dec.clone(),
    );
    if_else(
        or(is("%d"), is("%i")),
        dec,
        if_else(
            is("%u"),
            unsigned,
            if_else(
                is("%x"),
                hex,
                if_else(
                    is("%X"),
                    hex_up,
                    if_else(is("%o"), oct, invalid_arg("format_int")),
                ),
            ),
        ),
    )
}

/// `caml_array_concat` (`runtime/array.c`): the arrays of a list, joined.
fn array_concat(f: &mut Fresh, x: &[FrontendExpr]) -> FrontendExpr {
    let l = a(x, 0);
    // Sum the lengths, then copy.
    let walk = |f: &mut Fresh,
                cur: &str,
                each: &dyn Fn(&mut Fresh, FrontendExpr) -> FrontendExpr|
     -> FrontendExpr {
        let hd = f.fresh("_h");
        let tl = f.fresh("_t");
        let body = each(f, var(&hd));
        let next = set(cur, var(&tl));
        let on_cons = seq(f, vec![body], next);
        let step = case_expr(
            get(cur),
            vec![FrontendAlt {
                tag: TAG_CONS,
                ctor_name: "_Cons".to_owned(),
                bindings: vec![hd, tl],
                body: on_cons,
            }],
            Some(unit()),
        );
        let is_cons = case_expr(
            get(cur),
            vec![FrontendAlt {
                tag: TAG_NIL,
                ctor_name: "Nil".to_owned(),
                bindings: Vec::new(),
                body: bool_lit(false),
            }],
            Some(bool_lit(true)),
        );
        while_loop(is_cons, step)
    };
    cell(f, int(0), |f, total| {
        cell(f, l.clone(), |f, cur| {
            let count = walk(f, cur, &|_, arr| {
                set(
                    total,
                    p2(PrimOp::Add, get(total), p1(PrimOp::ArrayLen, arr)),
                )
            });
            bind(f, p2(PrimOp::ArrayNew, get(total), int(0)), |f, out| {
                cell(f, int(0), |f, pos| {
                    let reset = set(cur, l);
                    let copy = walk(f, cur, &|f, arr| {
                        bind(f, arr, |f, arr| {
                            let each = for_up(f, int(0), p1(PrimOp::ArrayLen, var(arr)), |_, i| {
                                prim(
                                    PrimOp::ArraySet,
                                    vec![
                                        var(out),
                                        p2(PrimOp::Add, get(pos), i.clone()),
                                        p2(PrimOp::ArrayGet, var(arr), i),
                                    ],
                                )
                            });
                            let adv = set(
                                pos,
                                p2(PrimOp::Add, get(pos), p1(PrimOp::ArrayLen, var(arr))),
                            );
                            seq(f, vec![each], adv)
                        })
                    });
                    seq(f, vec![count, reset, copy], var(out))
                })
            })
        })
    })
}

/// The entry of the primitive `name`.
#[allow(clippy::too_many_lines)]
pub(crate) fn lookup(name: &str) -> Option<Builder> {
    use PrimOp as P;
    let b: Builder = match name {
        // Group 1: the representation (`%identity`, `%field0`, references), the integers,
        // the characters and the booleans (`lambda/translprim.ml`; `runtime/ints.c`).
        "%identity" | "%opaque" | "%obj_magic" | "%int_as_pointer" => |_, x| a(x, 0),
        "%ignore" => |f, x| seq(f, vec![a(x, 0)], unit()),
        "%raise" | "%raise_notrace" | "%reraise" => |_, x| throw_expr(a(x, 0)),
        "%makemutable" => |_, x| p1(P::RefNew, a(x, 0)),
        "%field0" | "%field0_immut" => |f, x| pair_field(f, a(x, 0), 0),
        "%field1" | "%field1_immut" => |f, x| pair_field(f, a(x, 0), 1),
        "%setfield0" => |_, x| p2(P::RefSet, a(x, 0), a(x, 1)),
        "%incr" => |_, x| {
            p2(
                P::RefSet,
                a(x, 0),
                p2(P::Add, p1(P::RefGet, a(x, 0)), int(1)),
            )
        },
        "%decr" => |_, x| {
            p2(
                P::RefSet,
                a(x, 0),
                p2(P::Sub, p1(P::RefGet, a(x, 0)), int(1)),
            )
        },
        "%apply" => |_, x| call_closure(a(x, 0), vec![a(x, 1)]),
        "%revapply" => |_, x| call_closure(a(x, 1), vec![a(x, 0)]),
        "%sequand" => |_, x| if_else(a(x, 0), a(x, 1), bool_lit(false)),
        "%sequor" => |_, x| if_else(a(x, 0), bool_lit(true), a(x, 1)),
        "%boolnot" => |_, x| not(a(x, 0)),
        "%equal" | "%eq" => |_, x| p2(P::Eq, a(x, 0), a(x, 1)),
        "%notequal" | "%noteq" => |_, x| p2(P::Ne, a(x, 0), a(x, 1)),
        "%lessthan" => |_, x| p2(P::Lt, a(x, 0), a(x, 1)),
        "%greaterthan" => |_, x| p2(P::Gt, a(x, 0), a(x, 1)),
        "%lessequal" => |_, x| p2(P::Le, a(x, 0), a(x, 1)),
        "%greaterequal" => |_, x| p2(P::Ge, a(x, 0), a(x, 1)),
        "%compare" => |_, x| compare_with(a(x, 0), a(x, 1), P::Lt, P::Gt),
        "%negint" => |_, x| p1(P::Neg, a(x, 0)),
        "%succint" => |_, x| p2(P::Add, a(x, 0), int(1)),
        "%predint" => |_, x| p2(P::Sub, a(x, 0), int(1)),
        "%addint" => |_, x| p2(P::Add, a(x, 0), a(x, 1)),
        "%subint" => |_, x| p2(P::Sub, a(x, 0), a(x, 1)),
        "%mulint" => |_, x| p2(P::Mul, a(x, 0), a(x, 1)),
        "%divint" => |_, x| div_checked(a(x, 0), a(x, 1), P::Div),
        "%modint" => |_, x| div_checked(a(x, 0), a(x, 1), P::Mod),
        "%andint" => |_, x| p2(P::BitAnd, a(x, 0), a(x, 1)),
        "%orint" => |_, x| p2(P::BitOr, a(x, 0), a(x, 1)),
        "%xorint" => |_, x| p2(P::BitXor, a(x, 0), a(x, 1)),
        "%lslint" => |_, x| p2(P::Shl, a(x, 0), a(x, 1)),
        "%lsrint" => |_, x| p2(P::LShr, a(x, 0), a(x, 1)),
        "%asrint" => |_, x| p2(P::AShr, a(x, 0), a(x, 1)),
        "%loc_LOC" | "%loc_FILE" | "%loc_MODULE" | "%loc_FUNCTION" => {
            |_, x| loc_value(str_lit(""), x)
        }
        "%loc_LINE" => |_, x| loc_value(int(0), x),
        "%loc_POS" => |_, x| {
            loc_value(
                make_con(
                    TAG_TUPLE4,
                    "_Tuple4",
                    vec![str_lit(""), int(0), int(0), int(0)],
                ),
                x,
            )
        },
        "%bswap16" => |f, x| bswap_bytes(f, a(x, 0), 2),
        "%bswap_int32" => |f, x| bswap_bytes(f, a(x, 0), 4),
        "%bswap_int64" | "%bswap_native" => |f, x| bswap_bytes(f, a(x, 0), 8),
        "caml_int_of_string" => int_of_string,
        "caml_format_int" => format_int,
        "caml_int_compare" => |_, x| compare_with(a(x, 0), a(x, 1), P::Lt, P::Gt),

        // Group 2: strings and byte sequences (`String`, `Bytes`, `Buffer`; `runtime/str.c`).
        // A string and a byte sequence have the same representation in mimoid.
        "%string_length" => |_, x| p1(P::StrLen, a(x, 0)),
        "%bytes_length" => |_, x| p1(P::BytesLen, a(x, 0)),
        "%string_unsafe_get" | "%bytes_unsafe_get" => |_, x| p2(P::BytesGet, a(x, 0), a(x, 1)),
        "%string_safe_get" | "%bytes_safe_get" => |_, x| {
            checked(
                a(x, 1),
                p1(P::BytesLen, a(x, 0)),
                p2(P::BytesGet, a(x, 0), a(x, 1)),
            )
        },
        "%bytes_unsafe_set" | "%string_unsafe_set" => {
            |_, x| prim(P::BytesSet, vec![a(x, 0), a(x, 1), a(x, 2)])
        }
        "%bytes_safe_set" => |_, x| {
            checked(
                a(x, 1),
                p1(P::BytesLen, a(x, 0)),
                prim(P::BytesSet, vec![a(x, 0), a(x, 1), a(x, 2)]),
            )
        },
        "%caml_bytes_get16" | "%caml_string_get16" => |f, x| bytes_get_le(f, x, 2, true),
        "%caml_bytes_get16u" | "%caml_string_get16u" => |f, x| bytes_get_le(f, x, 2, false),
        "%caml_bytes_get32" | "%caml_string_get32" => |f, x| bytes_get_le(f, x, 4, true),
        "%caml_bytes_get32u" | "%caml_string_get32u" => |f, x| bytes_get_le(f, x, 4, false),
        "%caml_bytes_get64" | "%caml_string_get64" => |f, x| bytes_get_le(f, x, 8, true),
        "%caml_bytes_get64u" | "%caml_string_get64u" => |f, x| bytes_get_le(f, x, 8, false),
        "%caml_bytes_set16" | "%caml_string_set16" => |f, x| bytes_set_le(f, x, 2, true),
        "%caml_bytes_set16u" | "%caml_string_set16u" => |f, x| bytes_set_le(f, x, 2, false),
        "%caml_bytes_set32" | "%caml_string_set32" => |f, x| bytes_set_le(f, x, 4, true),
        "%caml_bytes_set32u" | "%caml_string_set32u" => |f, x| bytes_set_le(f, x, 4, false),
        "%caml_bytes_set64" | "%caml_string_set64" => |f, x| bytes_set_le(f, x, 8, true),
        "%caml_bytes_set64u" | "%caml_string_set64u" => |f, x| bytes_set_le(f, x, 8, false),
        "%bytes_to_string" | "%bytes_of_string" => |_, x| a(x, 0),
        "caml_create_bytes" => |_, x| {
            if_else(
                p2(P::Lt, a(x, 0), int(0)),
                invalid_arg("Bytes.create"),
                p1(P::BytesNew, a(x, 0)),
            )
        },
        "caml_fill_bytes" => |f, x| {
            let (s, ofs, len, c) = (a(x, 0), a(x, 1), a(x, 2), a(x, 3));
            for_up(f, int(0), len, move |_, i| {
                prim(P::BytesSet, vec![s, p2(P::Add, ofs, i), c])
            })
        },
        "caml_blit_bytes" | "caml_blit_string" => blit_bytes_move,
        "caml_string_equal" | "caml_bytes_equal" => |_, x| p2(P::StrEq, a(x, 0), a(x, 1)),
        "caml_string_notequal" | "caml_bytes_notequal" => {
            |_, x| not(p2(P::StrEq, a(x, 0), a(x, 1)))
        }
        "caml_string_compare" | "caml_bytes_compare" => compare_strings,

        // Group 3: arrays (`Array`; `runtime/array.c`). `caml_hash` is not in the table.
        "%array_length" | "%floatarray_length" => |_, x| p1(P::ArrayLen, a(x, 0)),
        "%array_unsafe_get" | "%floatarray_unsafe_get" => |_, x| p2(P::ArrayGet, a(x, 0), a(x, 1)),
        "%array_safe_get" | "%floatarray_safe_get" => |_, x| {
            checked(
                a(x, 1),
                p1(P::ArrayLen, a(x, 0)),
                p2(P::ArrayGet, a(x, 0), a(x, 1)),
            )
        },
        "%array_unsafe_set" | "%floatarray_unsafe_set" => {
            |_, x| prim(P::ArraySet, vec![a(x, 0), a(x, 1), a(x, 2)])
        }
        "%array_safe_set" | "%floatarray_safe_set" => |_, x| {
            checked(
                a(x, 1),
                p1(P::ArrayLen, a(x, 0)),
                prim(P::ArraySet, vec![a(x, 0), a(x, 1), a(x, 2)]),
            )
        },
        "caml_make_vect" | "caml_array_make" => |_, x| {
            if_else(
                p2(P::Lt, a(x, 0), int(0)),
                invalid_arg("Array.make"),
                p2(P::ArrayNew, a(x, 0), a(x, 1)),
            )
        },
        "caml_make_float_vect" | "caml_floatarray_create" | "caml_array_create_float" => {
            |_, x| p2(P::ArrayNew, a(x, 0), float_lit(0.0))
        }
        "caml_floatarray_make" => |_, x| p2(P::ArrayNew, a(x, 0), a(x, 1)),
        "caml_array_sub" | "caml_floatarray_sub" => |f, x| array_sub(f, a(x, 0), a(x, 1), a(x, 2)),
        "caml_array_append" | "caml_floatarray_append" => |f, x| {
            let (s, t) = (a(x, 0), a(x, 1));
            let ls = p1(P::ArrayLen, s.clone());
            let lt = p1(P::ArrayLen, t.clone());
            bind(
                f,
                p2(P::ArrayNew, p2(P::Add, ls.clone(), lt.clone()), int(0)),
                |f, out| {
                    let first = blit_array(f, &[s, int(0), var(out), int(0), ls.clone()]);
                    let second = blit_array(f, &[t, int(0), var(out), ls, lt]);
                    seq(f, vec![first, second], var(out))
                },
            )
        },
        "caml_array_concat" | "caml_floatarray_concat" => array_concat,
        "caml_array_blit" | "caml_floatarray_blit" => blit_array,
        "caml_array_fill" | "caml_floatarray_fill" => |f, x| {
            let (arr, ofs, len, v) = (a(x, 0), a(x, 1), a(x, 2), a(x, 3));
            for_up(f, int(0), len, move |_, i| {
                prim(P::ArraySet, vec![arr, p2(P::Add, ofs, i), v])
            })
        },

        // Group 4: the fixed-width integers and the floating-point numbers (`Int32`, `Int64`,
        // `Nativeint`, `Float`; `runtime/ints.c`, `runtime/floats.c`). An `int64` and a
        // `nativeint` are the 64-bit integers of mimoid; an `int32` wraps at 32 bits.
        "%int64_of_int"
        | "%int64_to_int"
        | "%int64_of_nativeint"
        | "%int64_to_nativeint"
        | "%int64_of_int32"
        | "%int32_to_int"
        | "%nativeint_of_int"
        | "%nativeint_to_int"
        | "%nativeint_of_int32"
        | "%int32_of_nativeint" => |_, x| a(x, 0),
        "%int32_of_int" | "%int64_to_int32" | "%nativeint_to_int32" => |_, x| wrap(a(x, 0), 32),
        "%int64_neg" | "%nativeint_neg" => |_, x| p1(P::Neg, a(x, 0)),
        "%int64_add" | "%nativeint_add" => |_, x| p2(P::Add, a(x, 0), a(x, 1)),
        "%int64_sub" | "%nativeint_sub" => |_, x| p2(P::Sub, a(x, 0), a(x, 1)),
        "%int64_mul" | "%nativeint_mul" => |_, x| p2(P::Mul, a(x, 0), a(x, 1)),
        "%int64_div" | "%nativeint_div" => |_, x| div_checked(a(x, 0), a(x, 1), P::Div),
        "%int64_mod" | "%nativeint_mod" => |_, x| div_checked(a(x, 0), a(x, 1), P::Mod),
        "%int64_and" | "%nativeint_and" => |_, x| p2(P::BitAnd, a(x, 0), a(x, 1)),
        "%int64_or" | "%nativeint_or" => |_, x| p2(P::BitOr, a(x, 0), a(x, 1)),
        "%int64_xor" | "%nativeint_xor" => |_, x| p2(P::BitXor, a(x, 0), a(x, 1)),
        "%int64_lsl" | "%nativeint_lsl" => |_, x| p2(P::Shl, a(x, 0), a(x, 1)),
        "%int64_lsr" | "%nativeint_lsr" => |_, x| p2(P::LShr, a(x, 0), a(x, 1)),
        "%int64_asr" | "%nativeint_asr" => |_, x| p2(P::AShr, a(x, 0), a(x, 1)),
        "%int32_neg" => |_, x| wrap(p1(P::Neg, a(x, 0)), 32),
        "%int32_add" => |_, x| wrap(p2(P::Add, a(x, 0), a(x, 1)), 32),
        "%int32_sub" => |_, x| wrap(p2(P::Sub, a(x, 0), a(x, 1)), 32),
        "%int32_mul" => |_, x| wrap(p2(P::Mul, a(x, 0), a(x, 1)), 32),
        "%int32_div" => |_, x| wrap(div_checked(a(x, 0), a(x, 1), P::Div), 32),
        "%int32_mod" => |_, x| div_checked(a(x, 0), a(x, 1), P::Mod),
        "%int32_and" => |_, x| p2(P::BitAnd, a(x, 0), a(x, 1)),
        "%int32_or" => |_, x| p2(P::BitOr, a(x, 0), a(x, 1)),
        "%int32_xor" => |_, x| p2(P::BitXor, a(x, 0), a(x, 1)),
        "%int32_lsl" => |_, x| wrap(p2(P::Shl, a(x, 0), a(x, 1)), 32),
        "%int32_lsr" => |_, x| {
            wrap(
                p2(P::LShr, p2(P::BitAnd, a(x, 0), int(0xFFFF_FFFF)), a(x, 1)),
                32,
            )
        },
        "%int32_asr" => |_, x| p2(P::AShr, a(x, 0), a(x, 1)),
        "caml_int64_of_string" | "caml_nativeint_of_string" => int_of_string,
        "caml_int32_of_string" => |f, x| {
            let parsed = int_of_string(f, x);
            bind(f, parsed, |_, v| {
                if_else(
                    or(
                        p2(P::Lt, var(v), int(-(1i64 << 31))),
                        p2(P::Gt, var(v), int((1i64 << 32) - 1)),
                    ),
                    failure("Int32.of_string"),
                    wrap(var(v), 32),
                )
            })
        },
        "caml_int64_format" | "caml_nativeint_format" | "caml_int32_format" => format_int,
        "%floatofint" | "caml_int64_to_float" | "caml_int32_to_float" => {
            |_, x| p1(P::IntToFloat, a(x, 0))
        }
        "%intoffloat" | "caml_int64_of_float" => |_, x| p1(P::FloatToInt, a(x, 0)),
        "caml_int32_of_float" => |_, x| wrap(p1(P::FloatToInt, a(x, 0)), 32),
        "%negfloat" => |_, x| p1(P::FNeg, a(x, 0)),
        "%absfloat" => |_, x| p1(P::FAbs, a(x, 0)),
        "%addfloat" => |_, x| p2(P::FAdd, a(x, 0), a(x, 1)),
        "%subfloat" => |_, x| p2(P::FSub, a(x, 0), a(x, 1)),
        "%mulfloat" => |_, x| p2(P::FMul, a(x, 0), a(x, 1)),
        "%divfloat" => |_, x| p2(P::FDiv, a(x, 0), a(x, 1)),
        "caml_sqrt_float" => |_, x| p1(P::FSqrt, a(x, 0)),

        // Group 5: exceptions and `Printexc` (`runtime/backtrace.c`, `runtime/callback.c`).
        // A backtrace is never recorded; `Lazy` and `Obj` beyond `%identity` are not in
        // the table.
        "%raise_with_backtrace" => |_, x| throw_expr(a(x, 0)),
        "caml_register_named_value" | "caml_record_backtrace" => |_, _| unit(),
        "caml_backtrace_status" => |_, _| bool_lit(false),

        // Group 6: input and output through the host effect `rt_putstr` (ADR 0018;
        // `runtime/io.c`). A channel is its file descriptor.
        "caml_ml_open_descriptor_out" | "caml_ml_open_descriptor_in" => |_, x| a(x, 0),
        "caml_ml_output" | "caml_ml_output_bytes" => |f, x| {
            let (s, ofs, len) = (a(x, 1), a(x, 2), a(x, 3));
            let whole = if_else(
                p2(P::Eq, ofs.clone(), int(0)),
                p2(P::Eq, len.clone(), p1(P::StrLen, s.clone())),
                bool_lit(false),
            );
            let all = put(f, s.clone());
            let part = put(f, prim(P::StrSlice, vec![s, ofs, len]));
            if_else(whole, all, part)
        },
        "caml_ml_output_char" => |f, x| {
            let s = byte_string(f, a(x, 1));
            put(f, s)
        },
        "caml_ml_flush" | "caml_ml_set_channel_name" | "caml_ml_set_binary_mode" => |_, _| unit(),
        "caml_ml_out_channels_list" => |_, _| make_con(TAG_NIL, "Nil", Vec::new()),
        _ => return None,
    };
    Some(b)
}
