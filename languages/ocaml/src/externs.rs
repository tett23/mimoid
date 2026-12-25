//! The table of the `external`s of the embedded standard library (ADR 0064).
//!
//! An `external` is looked up by the first string of its declaration (`"%identity"`,
//! `"caml_string_length"`). An entry builds the body of the function the `external` lowers to
//! from mimoid operations: a `%` primitive follows the OCaml compiler (`lambda/translprim.ml`),
//! a `caml_` primitive follows its C implementation in ocaml/ocaml `runtime/`. The parameters
//! of the function are variables, so a builder may use an argument more than once. An
//! `external` without an entry is an `unsupported external` where it is called (`I3`). The
//! groups follow the order of the ADR.

use crate::compare;
use crate::stdlib::PRINTF;
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp};
use mimoid_lang_common::ir::{
    Fresh, app, bool_lit, call_closure, case_expr, ctor_hash, float_lit, if_else, int, let_in,
    make_con, prim, rt_putstr, str_lit, throw_expr, unit, var, while_loop,
};

/// Builds the body of an `external` from its parameters.
pub(crate) type Builder = fn(&mut Fresh, &[FrontendExpr]) -> FrontendExpr;

const TAG_NIL: u32 = 100;
const TAG_CONS: u32 = 101;
const TAG_TUPLE2: u32 = 104;
const TAG_TUPLE4: u32 = 106;

/// The constructor that `exit` throws.
pub(crate) const EXIT: &str = "_Exit";

/// The function that writes a string to the standard error (ADR 0279).
pub(crate) const PUT_STDERR: &str = "ocaml_put_stderr";

/// The primitive that makes a channel from a file descriptor.
pub(crate) const OPEN_OUT: &str = "caml_ml_open_descriptor_out";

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
    // Not an exception of OCaml: `exit n` throws it, and only the entry catches it (ADR 0279).
    (EXIT, 1),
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

pub(crate) fn invalid_arg(msg: &str) -> FrontendExpr {
    raise_predef("Invalid_argument", vec![str_lit(msg)])
}

/// `Sys.max_array_length` and `Sys.max_string_length` of a 64-bit OCaml (ADR 0258).
const MAX_ARRAY_LENGTH: i64 = (1 << 54) - 1;
const MAX_STRING_LENGTH: i64 = (1 << 57) - 9;

/// `body` when `0 <= len <= max`, else `Invalid_argument name`. `len` has no effects.
fn length_checked(name: &str, len: FrontendExpr, max: i64, body: FrontendExpr) -> FrontendExpr {
    if matches!(len, FrontendExpr::IntLit(n) if (0..=max).contains(&n)) {
        return body;
    }
    let bad = or(
        p2(PrimOp::Lt, len.clone(), int(0)),
        p2(PrimOp::Gt, len, int(max)),
    );
    if_else(bad, invalid_arg(name), body)
}

fn array_new_checked(name: &str, len: FrontendExpr, init: FrontendExpr) -> FrontendExpr {
    let new = p2(PrimOp::ArrayNew, len.clone(), init);
    length_checked(name, len, MAX_ARRAY_LENGTH, new)
}

fn failure(msg: &str) -> FrontendExpr {
    raise_predef("Failure", vec![str_lit(msg)])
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
fn checked_range(
    i: FrontendExpr,
    len: FrontendExpr,
    width: usize,
    body: FrontendExpr,
) -> FrontendExpr {
    let oob = if width == 1 {
        // A negative index is a large unsigned one.
        p2(PrimOp::UGe, i, len)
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

/// Little-endian multi-byte read of `nbytes` bytes from `b` starting at `base_idx`.
fn bytes_le_read_at(b: &str, base_idx: FrontendExpr, nbytes: usize) -> FrontendExpr {
    let mut acc: Option<FrontendExpr> = None;
    for k in 0..nbytes {
        let idx = if k == 0 {
            base_idx.clone()
        } else {
            p2(PrimOp::Add, base_idx.clone(), int(k as i64))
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
    if nbytes == 4 { wrap(val, 32) } else { val }
}

/// Little-endian multi-byte read of `nbytes` bytes from `bytes`/`string` at `idx`.
fn bytes_get_le(f: &mut Fresh, x: &[FrontendExpr], nbytes: usize, safe: bool) -> FrontendExpr {
    bind(f, a(x, 0), |f, b| {
        bind(f, a(x, 1), |_, i| {
            let val = bytes_le_read_at(b, var(i), nbytes);
            if safe {
                checked_range(var(i), p1(PrimOp::BytesLen, var(b)), nbytes, val)
            } else {
                val
            }
        })
    })
}

/// Little-endian multi-byte write of `nbytes` bytes into `b` starting at `base_idx`.
fn bytes_le_write_at(
    f: &mut Fresh,
    b: &str,
    base_idx: FrontendExpr,
    v: &str,
    nbytes: usize,
) -> FrontendExpr {
    let writes: Vec<FrontendExpr> = (0..nbytes)
        .map(|k| {
            let idx = if k == 0 {
                base_idx.clone()
            } else {
                p2(PrimOp::Add, base_idx.clone(), int(k as i64))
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
    seq(f, writes, unit())
}

/// Little-endian multi-byte write of `nbytes` bytes into `bytes`/`string` at `idx`.
fn bytes_set_le(f: &mut Fresh, x: &[FrontendExpr], nbytes: usize, safe: bool) -> FrontendExpr {
    bind(f, a(x, 0), |f, b| {
        bind(f, a(x, 1), |f, i| {
            bind(f, a(x, 2), |f, v| {
                let write_seq = bytes_le_write_at(f, b, var(i), v, nbytes);
                if safe {
                    checked_range(var(i), p1(PrimOp::BytesLen, var(b)), nbytes, write_seq)
                } else {
                    write_seq
                }
            })
        })
    })
}

fn ba_and(x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    if_else(x, y, bool_lit(false))
}

fn is_ba_con(scrutinee: FrontendExpr, sym: &str) -> FrontendExpr {
    case_expr(
        scrutinee,
        vec![FrontendAlt {
            tag: ctor_hash(sym),
            ctor_name: sym.to_owned(),
            bindings: Vec::new(),
            body: bool_lit(true),
        }],
        Some(bool_lit(false)),
    )
}

fn is_ba_fortran(layout: &str) -> FrontendExpr {
    is_ba_con(var(layout), "Bigarray__Fortran_layout")
}

fn is_ba_byte_kind(kind: &str) -> FrontendExpr {
    or(
        is_ba_con(var(kind), "Bigarray__Char"),
        or(
            is_ba_con(var(kind), "Bigarray__Int8_signed"),
            is_ba_con(var(kind), "Bigarray__Int8_unsigned"),
        ),
    )
}

fn make_bigarray(
    is_bytes: FrontendExpr,
    kind: FrontendExpr,
    layout: FrontendExpr,
    dims: FrontendExpr,
    offset: FrontendExpr,
    bytes_data: FrontendExpr,
    array_data: FrontendExpr,
) -> FrontendExpr {
    make_con(
        ctor_hash("_Bigarray"),
        "_Bigarray",
        vec![is_bytes, kind, layout, dims, offset, bytes_data, array_data],
    )
}

struct BaFields<'a> {
    is_bytes: &'a str,
    kind: &'a str,
    layout: &'a str,
    dims: &'a str,
    offset: &'a str,
    bytes_data: &'a str,
    array_data: &'a str,
}

fn unpack_bigarray(
    f: &mut Fresh,
    ba: FrontendExpr,
    body: impl FnOnce(&mut Fresh, BaFields<'_>) -> FrontendExpr,
) -> FrontendExpr {
    let scrut = f.fresh("_ba_scrut");
    let is_bytes = f.fresh("_ba_ib");
    let kind = f.fresh("_ba_k");
    let layout = f.fresh("_ba_l");
    let dims = f.fresh("_ba_d");
    let offset = f.fresh("_ba_o");
    let bytes_data = f.fresh("_ba_bd");
    let array_data = f.fresh("_ba_ad");
    let inner = body(
        f,
        BaFields {
            is_bytes: &is_bytes,
            kind: &kind,
            layout: &layout,
            dims: &dims,
            offset: &offset,
            bytes_data: &bytes_data,
            array_data: &array_data,
        },
    );
    // Reference `scrut` inside the branch so Perceus reuse never mutates a
    // borrowed Bigarray view in place across `sub`, `slice`, or `reshape`.
    let guarded = if_else(
        p2(PrimOp::Ge, p1(PrimOp::ArrayLen, var(&dims)), int(0)),
        inner,
        var(&scrut),
    );
    let_in(
        scrut.clone(),
        ba,
        case_expr(
            var(&scrut),
            vec![FrontendAlt {
                tag: ctor_hash("_Bigarray"),
                ctor_name: "_Bigarray".to_owned(),
                bindings: vec![is_bytes, kind, layout, dims, offset, bytes_data, array_data],
                body: guarded,
            }],
            None,
        ),
    )
}

fn ba_copy_dims(f: &mut Fresh, dims: &str) -> FrontendExpr {
    bind(f, p1(PrimOp::ArrayLen, var(dims)), |f, n| {
        bind(f, p2(PrimOp::ArrayNew, var(n), int(0)), |f, out| {
            let copy = for_up(f, int(0), var(n), |_, i| {
                prim(
                    PrimOp::ArraySet,
                    vec![var(out), i.clone(), p2(PrimOp::ArrayGet, var(dims), i)],
                )
            });
            seq(f, vec![copy], var(out))
        })
    })
}

fn ba_product_range(f: &mut Fresh, dims: &str, lo: FrontendExpr, hi: FrontendExpr) -> FrontendExpr {
    cell(f, int(1), |f, acc| {
        let lp = for_up(f, lo, hi, |_, i| {
            set(
                acc,
                p2(PrimOp::Mul, get(acc), p2(PrimOp::ArrayGet, var(dims), i)),
            )
        });
        seq(f, vec![lp], get(acc))
    })
}

/// The product of `dims`, or `-1`, which no array can have as its length, once a partial product
/// is above the length field of a value (ADR 0258). The dimensions are not negative.
fn ba_element_count(f: &mut Fresh, dims: &str, ndims: &str) -> FrontendExpr {
    let max = i64::from(u32::MAX);
    cell(f, int(1), |f, acc| {
        let lp = for_up(f, int(0), var(ndims), |_, i| {
            let d = p2(PrimOp::ArrayGet, var(dims), i);
            let product = if_else(
                p2(PrimOp::Gt, get(acc), p2(PrimOp::Div, int(max), d.clone())),
                int(-1),
                p2(PrimOp::Mul, get(acc), d.clone()),
            );
            let next = if_else(p2(PrimOp::Eq, d, int(0)), int(0), product);
            if_else(p2(PrimOp::Lt, get(acc), int(0)), unit(), set(acc, next))
        });
        seq(f, vec![lp], get(acc))
    })
}

fn ba_create(f: &mut Fresh, x: &[FrontendExpr]) -> FrontendExpr {
    bind(f, a(x, 0), |f, kind| {
        bind(f, a(x, 1), |f, layout| {
            bind(f, a(x, 2), |f, dims_in| {
                bind(f, p1(PrimOp::ArrayLen, var(dims_in)), |f, ndims| {
                    cell(f, bool_lit(false), |f, neg| {
                        let chk = for_up(f, int(0), var(ndims), |_, i| {
                            if_else(
                                p2(PrimOp::Lt, p2(PrimOp::ArrayGet, var(dims_in), i), int(0)),
                                set(neg, bool_lit(true)),
                                unit(),
                            )
                        });
                        let dims_copied = ba_copy_dims(f, dims_in);
                        let body = bind(f, dims_copied, |f, dims| {
                            let total_e = ba_element_count(f, dims, ndims);
                            bind(f, total_e, |f, total| {
                                bind(f, is_ba_byte_kind(kind), |_, ib| {
                                    let bytes_expr = if_else(
                                        var(ib),
                                        p1(PrimOp::BytesNew, var(total)),
                                        p1(PrimOp::BytesNew, int(0)),
                                    );
                                    let is_flt = or(
                                        is_ba_con(var(kind), "Bigarray__Float32"),
                                        or(
                                            is_ba_con(var(kind), "Bigarray__Float64"),
                                            is_ba_con(var(kind), "Bigarray__Float16"),
                                        ),
                                    );
                                    let arr_init = if_else(
                                        is_flt,
                                        p2(PrimOp::ArrayNew, var(total), float_lit(0.0)),
                                        p2(PrimOp::ArrayNew, var(total), int(0)),
                                    );
                                    let arr_expr = if_else(
                                        var(ib),
                                        p2(PrimOp::ArrayNew, int(0), int(0)),
                                        arr_init,
                                    );
                                    make_bigarray(
                                        var(ib),
                                        var(kind),
                                        var(layout),
                                        var(dims),
                                        int(0),
                                        bytes_expr,
                                        arr_expr,
                                    )
                                })
                            })
                        });
                        seq(
                            f,
                            vec![chk],
                            if_else(get(neg), invalid_arg("Bigarray.create"), body),
                        )
                    })
                })
            })
        })
    })
}

fn ba_read_linear(f: &mut Fresh, ba: &BaFields<'_>, lin: FrontendExpr) -> FrontendExpr {
    bind(f, lin, |f, idx| {
        let byte_val = bind(
            f,
            p2(PrimOp::BytesGet, var(ba.bytes_data), var(idx)),
            |_, b| {
                if_else(
                    is_ba_con(var(ba.kind), "Bigarray__Int8_signed"),
                    wrap(var(b), 8),
                    var(b),
                )
            },
        );
        let arr_val = p2(PrimOp::ArrayGet, var(ba.array_data), var(idx));
        if_else(var(ba.is_bytes), byte_val, arr_val)
    })
}

fn ba_write_linear(
    f: &mut Fresh,
    ba: &BaFields<'_>,
    lin: FrontendExpr,
    val: FrontendExpr,
) -> FrontendExpr {
    bind(f, lin, |f, idx| {
        bind(f, val, |_, v| {
            let byte_set = prim(
                PrimOp::BytesSet,
                vec![
                    var(ba.bytes_data),
                    var(idx),
                    p2(PrimOp::BitAnd, var(v), int(0xff)),
                ],
            );
            let arr_set = prim(PrimOp::ArraySet, vec![var(ba.array_data), var(idx), var(v)]);
            if_else(var(ba.is_bytes), byte_set, arr_set)
        })
    })
}

fn ba_linear_nd(
    f: &mut Fresh,
    ba: &BaFields<'_>,
    idxs: &[&str],
    safe: bool,
    err_msg: &'static str,
    cont: impl FnOnce(&mut Fresh, FrontendExpr) -> FrontendExpr,
) -> FrontendExpr {
    let n = idxs.len();
    let dims_n: Vec<String> = (0..n).map(|k| f.fresh(&format!("_d{k}"))).collect();
    let mut expr = bind(f, is_ba_fortran(ba.layout), |f, fortran| {
        let c_lin = {
            let mut acc = var(idxs[0]);
            for k in 1..n {
                acc = p2(
                    PrimOp::Add,
                    p2(PrimOp::Mul, acc, var(&dims_n[k])),
                    var(idxs[k]),
                );
            }
            p2(PrimOp::Add, var(ba.offset), acc)
        };
        let f_lin = {
            let mut acc = p2(PrimOp::Sub, var(idxs[n - 1]), int(1));
            for k in (0..(n - 1)).rev() {
                acc = p2(
                    PrimOp::Add,
                    p2(PrimOp::Mul, acc, var(&dims_n[k])),
                    p2(PrimOp::Sub, var(idxs[k]), int(1)),
                );
            }
            p2(PrimOp::Add, var(ba.offset), acc)
        };
        let lin_expr = if_else(var(fortran), f_lin, c_lin);
        let body = cont(f, lin_expr);
        if !safe {
            return body;
        }
        let mut ok = p2(
            PrimOp::Eq,
            p1(PrimOp::ArrayLen, var(ba.dims)),
            int(n as i64),
        );
        for k in 0..n {
            let adj = if_else(
                var(fortran),
                p2(PrimOp::Sub, var(idxs[k]), int(1)),
                var(idxs[k]),
            );
            let in_range = ba_and(
                p2(PrimOp::Ge, adj.clone(), int(0)),
                p2(PrimOp::Lt, adj, var(&dims_n[k])),
            );
            ok = ba_and(ok, in_range);
        }
        if_else(ok, body, invalid_arg(err_msg))
    });
    for k in (0..n).rev() {
        let dk_name = dims_n[k].clone();
        let val = p2(PrimOp::ArrayGet, var(ba.dims), int(k as i64));
        expr = let_in(dk_name, val, expr);
    }
    expr
}

fn ba_get_nd(f: &mut Fresh, x: &[FrontendExpr], n: usize, safe: bool) -> FrontendExpr {
    bind(f, a(x, 0), |f, ba_v| {
        let mut idx_names = Vec::with_capacity(n);
        for k in 0..n {
            idx_names.push(f.fresh(&format!("_i{k}")));
        }
        let inner = unpack_bigarray(f, var(ba_v), |f, ba| {
            let refs: Vec<&str> = idx_names.iter().map(String::as_str).collect();
            ba_linear_nd(f, &ba, &refs, safe, "index out of bounds", |f, lin| {
                ba_read_linear(f, &ba, lin)
            })
        });
        idx_names
            .into_iter()
            .enumerate()
            .rev()
            .fold(inner, |acc, (k, name)| let_in(name, a(x, k + 1), acc))
    })
}

fn ba_set_nd(f: &mut Fresh, x: &[FrontendExpr], n: usize, safe: bool) -> FrontendExpr {
    bind(f, a(x, 0), |f, ba_v| {
        let mut idx_names = Vec::with_capacity(n);
        for k in 0..n {
            idx_names.push(f.fresh(&format!("_i{k}")));
        }
        bind(f, a(x, n + 1), |f, val_v| {
            let inner = unpack_bigarray(f, var(ba_v), |f, ba| {
                let refs: Vec<&str> = idx_names.iter().map(String::as_str).collect();
                ba_linear_nd(f, &ba, &refs, safe, "index out of bounds", |f, lin| {
                    ba_write_linear(f, &ba, lin, var(val_v))
                })
            });
            idx_names
                .into_iter()
                .enumerate()
                .rev()
                .fold(inner, |acc, (k, name)| let_in(name, a(x, k + 1), acc))
        })
    })
}

fn ba_generic_linear(
    f: &mut Fresh,
    ba: &BaFields<'_>,
    idxs: &str,
    err_msg: &'static str,
    cont: impl FnOnce(&mut Fresh, FrontendExpr) -> FrontendExpr,
) -> FrontendExpr {
    bind(f, p1(PrimOp::ArrayLen, var(ba.dims)), |f, ndims| {
        bind(f, is_ba_fortran(ba.layout), |f, fortran| {
            cell(f, int(0), |f, acc| {
                cell(f, int(1), |f, stride| {
                    cell(f, bool_lit(false), |f, oob| {
                        let lp = for_up(f, int(0), var(ndims), |f, k| {
                            bind(f, p2(PrimOp::ArrayGet, var(ba.dims), k.clone()), |f, d| {
                                bind(f, p2(PrimOp::ArrayGet, var(idxs), k), |f, raw_idx| {
                                    let idx = if_else(
                                        var(fortran),
                                        p2(PrimOp::Sub, var(raw_idx), int(1)),
                                        var(raw_idx),
                                    );
                                    let bad = or(
                                        p2(PrimOp::Lt, idx.clone(), int(0)),
                                        p2(PrimOp::Ge, idx.clone(), var(d)),
                                    );
                                    let step_c = set(
                                        acc,
                                        p2(
                                            PrimOp::Add,
                                            p2(PrimOp::Mul, get(acc), var(d)),
                                            idx.clone(),
                                        ),
                                    );
                                    let step_f = seq(
                                        f,
                                        vec![set(
                                            acc,
                                            p2(
                                                PrimOp::Add,
                                                get(acc),
                                                p2(PrimOp::Mul, idx, get(stride)),
                                            ),
                                        )],
                                        set(stride, p2(PrimOp::Mul, get(stride), var(d))),
                                    );
                                    if_else(
                                        bad,
                                        set(oob, bool_lit(true)),
                                        if_else(var(fortran), step_f, step_c),
                                    )
                                })
                            })
                        });
                        let len_ok = p2(PrimOp::Eq, p1(PrimOp::ArrayLen, var(idxs)), var(ndims));
                        let ok = ba_and(len_ok.clone(), not(get(oob)));
                        let body = cont(f, p2(PrimOp::Add, var(ba.offset), get(acc)));
                        if_else(
                            len_ok,
                            seq(f, vec![lp], if_else(ok, body, invalid_arg(err_msg))),
                            invalid_arg(err_msg),
                        )
                    })
                })
            })
        })
    })
}

fn ba_sub(f: &mut Fresh, x: &[FrontendExpr]) -> FrontendExpr {
    bind(f, a(x, 0), |f, ba_v| {
        bind(f, a(x, 1), |f, ofs_v| {
            bind(f, a(x, 2), |f, len_v| {
                unpack_bigarray(f, var(ba_v), |f, ba| {
                    bind(f, p1(PrimOp::ArrayLen, var(ba.dims)), |f, ndims| {
                        bind(f, is_ba_fortran(ba.layout), |f, fortran| {
                            let outer_idx =
                                if_else(var(fortran), p2(PrimOp::Sub, var(ndims), int(1)), int(0));
                            let base_ofs = if_else(
                                var(fortran),
                                p2(PrimOp::Sub, var(ofs_v), int(1)),
                                var(ofs_v),
                            );
                            let outer_dim = p2(PrimOp::ArrayGet, var(ba.dims), outer_idx.clone());
                            let ok = ba_and(
                                p2(PrimOp::Gt, var(ndims), int(0)),
                                ba_and(
                                    p2(PrimOp::Ge, base_ofs.clone(), int(0)),
                                    ba_and(
                                        p2(PrimOp::Ge, var(len_v), int(0)),
                                        p2(
                                            PrimOp::Le,
                                            p2(PrimOp::Add, base_ofs.clone(), var(len_v)),
                                            outer_dim,
                                        ),
                                    ),
                                ),
                            );
                            let inner_lo = if_else(var(fortran), int(0), int(1));
                            let inner_hi = if_else(
                                var(fortran),
                                p2(PrimOp::Sub, var(ndims), int(1)),
                                var(ndims),
                            );
                            let stride = ba_product_range(f, ba.dims, inner_lo, inner_hi);
                            let dims_copied = ba_copy_dims(f, ba.dims);
                            let new_dims = bind(f, dims_copied, |f, nd| {
                                seq(
                                    f,
                                    vec![prim(
                                        PrimOp::ArraySet,
                                        vec![var(nd), outer_idx, var(len_v)],
                                    )],
                                    var(nd),
                                )
                            });
                            let new_ba = make_bigarray(
                                var(ba.is_bytes),
                                var(ba.kind),
                                var(ba.layout),
                                new_dims,
                                p2(
                                    PrimOp::Add,
                                    var(ba.offset),
                                    p2(PrimOp::Mul, base_ofs, stride),
                                ),
                                var(ba.bytes_data),
                                var(ba.array_data),
                            );
                            if_else(ok, new_ba, invalid_arg("Bigarray.sub"))
                        })
                    })
                })
            })
        })
    })
}

fn ba_slice(f: &mut Fresh, x: &[FrontendExpr]) -> FrontendExpr {
    bind(f, a(x, 0), |f, ba_v| {
        bind(f, a(x, 1), |f, coords| {
            unpack_bigarray(f, var(ba_v), |f, ba| {
                bind(f, p1(PrimOp::ArrayLen, var(ba.dims)), |f, ndims| {
                    bind(f, p1(PrimOp::ArrayLen, var(coords)), |f, m| {
                        bind(f, p2(PrimOp::Sub, var(ndims), var(m)), |f, rem| {
                            bind(f, is_ba_fortran(ba.layout), |f, fortran| {
                                cell(f, bool_lit(false), |f, oob| {
                                    let new_dims =
                                        bind(f, p2(PrimOp::ArrayNew, var(rem), int(0)), |f, nd| {
                                            let cp = for_up(f, int(0), var(rem), |_, i| {
                                                let src_i = if_else(
                                                    var(fortran),
                                                    i.clone(),
                                                    p2(PrimOp::Add, var(m), i.clone()),
                                                );
                                                prim(
                                                    PrimOp::ArraySet,
                                                    vec![
                                                        var(nd),
                                                        i,
                                                        p2(PrimOp::ArrayGet, var(ba.dims), src_i),
                                                    ],
                                                )
                                            });
                                            seq(f, vec![cp], var(nd))
                                        });
                                    let c_offset = cell(f, int(0), |f, acc| {
                                        let lp = for_up(f, int(0), var(m), |f, k| {
                                            bind(
                                                f,
                                                p2(PrimOp::ArrayGet, var(ba.dims), k.clone()),
                                                |f, d| {
                                                    bind(
                                                        f,
                                                        p2(PrimOp::ArrayGet, var(coords), k),
                                                        |_, idx| {
                                                            let bad = or(
                                                                p2(PrimOp::Lt, var(idx), int(0)),
                                                                p2(PrimOp::Ge, var(idx), var(d)),
                                                            );
                                                            if_else(
                                                                bad,
                                                                set(oob, bool_lit(true)),
                                                                set(
                                                                    acc,
                                                                    p2(
                                                                        PrimOp::Add,
                                                                        p2(
                                                                            PrimOp::Mul,
                                                                            get(acc),
                                                                            var(d),
                                                                        ),
                                                                        var(idx),
                                                                    ),
                                                                ),
                                                            )
                                                        },
                                                    )
                                                },
                                            )
                                        });
                                        let sub_stride =
                                            ba_product_range(f, ba.dims, var(m), var(ndims));
                                        seq(f, vec![lp], p2(PrimOp::Mul, get(acc), sub_stride))
                                    });
                                    let f_offset = cell(f, int(0), |f, acc| {
                                        let init_stride =
                                            ba_product_range(f, ba.dims, int(0), var(rem));
                                        cell(f, init_stride, |f, stride| {
                                            let lp = for_up(f, int(0), var(m), |f, j| {
                                                let d_idx = p2(PrimOp::Add, var(rem), j.clone());
                                                bind(
                                                    f,
                                                    p2(PrimOp::ArrayGet, var(ba.dims), d_idx),
                                                    |f, d| {
                                                        bind(
                                                            f,
                                                            p2(
                                                                PrimOp::Sub,
                                                                p2(
                                                                    PrimOp::ArrayGet,
                                                                    var(coords),
                                                                    j,
                                                                ),
                                                                int(1),
                                                            ),
                                                            |f, idx| {
                                                                let bad = or(
                                                                    p2(
                                                                        PrimOp::Lt,
                                                                        var(idx),
                                                                        int(0),
                                                                    ),
                                                                    p2(
                                                                        PrimOp::Ge,
                                                                        var(idx),
                                                                        var(d),
                                                                    ),
                                                                );
                                                                let ok_step = seq(
                                                                    f,
                                                                    vec![set(
                                                                        acc,
                                                                        p2(
                                                                            PrimOp::Add,
                                                                            get(acc),
                                                                            p2(
                                                                                PrimOp::Mul,
                                                                                var(idx),
                                                                                get(stride),
                                                                            ),
                                                                        ),
                                                                    )],
                                                                    set(
                                                                        stride,
                                                                        p2(
                                                                            PrimOp::Mul,
                                                                            get(stride),
                                                                            var(d),
                                                                        ),
                                                                    ),
                                                                );
                                                                if_else(
                                                                    bad,
                                                                    set(oob, bool_lit(true)),
                                                                    ok_step,
                                                                )
                                                            },
                                                        )
                                                    },
                                                )
                                            });
                                            seq(f, vec![lp], get(acc))
                                        })
                                    });
                                    let rel = if_else(var(fortran), f_offset, c_offset);
                                    let shape_ok = p2(PrimOp::Lt, var(m), var(ndims));
                                    bind(f, rel, |_, rel_ofs| {
                                        let new_ba = make_bigarray(
                                            var(ba.is_bytes),
                                            var(ba.kind),
                                            var(ba.layout),
                                            new_dims,
                                            p2(PrimOp::Add, var(ba.offset), var(rel_ofs)),
                                            var(ba.bytes_data),
                                            var(ba.array_data),
                                        );
                                        if_else(
                                            ba_and(shape_ok, not(get(oob))),
                                            new_ba,
                                            invalid_arg("Bigarray.slice"),
                                        )
                                    })
                                })
                            })
                        })
                    })
                })
            })
        })
    })
}

fn ba_blit(f: &mut Fresh, x: &[FrontendExpr]) -> FrontendExpr {
    bind(f, a(x, 0), |f, src_v| {
        bind(f, a(x, 1), |f, dst_v| {
            unpack_bigarray(f, var(src_v), |f, src| {
                unpack_bigarray(f, var(dst_v), |f, dst| {
                    bind(f, p1(PrimOp::ArrayLen, var(src.dims)), |f, nd| {
                        cell(
                            f,
                            p2(PrimOp::Eq, var(nd), p1(PrimOp::ArrayLen, var(dst.dims))),
                            |f, same| {
                                let chk = if_else(
                                    get(same),
                                    for_up(f, int(0), var(nd), |_, k| {
                                        if_else(
                                            p2(
                                                PrimOp::Ne,
                                                p2(PrimOp::ArrayGet, var(src.dims), k.clone()),
                                                p2(PrimOp::ArrayGet, var(dst.dims), k),
                                            ),
                                            set(same, bool_lit(false)),
                                            unit(),
                                        )
                                    }),
                                    unit(),
                                );
                                let total_e = ba_product_range(f, src.dims, int(0), var(nd));
                                let copy = bind(f, total_e, |f, total| {
                                    let copy_bytes_fwd = for_up(f, int(0), var(total), |_, i| {
                                        prim(
                                            PrimOp::BytesSet,
                                            vec![
                                                var(dst.bytes_data),
                                                p2(PrimOp::Add, var(dst.offset), i.clone()),
                                                p2(
                                                    PrimOp::BytesGet,
                                                    var(src.bytes_data),
                                                    p2(PrimOp::Add, var(src.offset), i),
                                                ),
                                            ],
                                        )
                                    });
                                    let copy_bytes_bwd = for_up(f, int(0), var(total), |_, i| {
                                        let rev =
                                            p2(PrimOp::Sub, p2(PrimOp::Sub, var(total), int(1)), i);
                                        prim(
                                            PrimOp::BytesSet,
                                            vec![
                                                var(dst.bytes_data),
                                                p2(PrimOp::Add, var(dst.offset), rev.clone()),
                                                p2(
                                                    PrimOp::BytesGet,
                                                    var(src.bytes_data),
                                                    p2(PrimOp::Add, var(src.offset), rev),
                                                ),
                                            ],
                                        )
                                    });
                                    let copy_arr_fwd = for_up(f, int(0), var(total), |_, i| {
                                        prim(
                                            PrimOp::ArraySet,
                                            vec![
                                                var(dst.array_data),
                                                p2(PrimOp::Add, var(dst.offset), i.clone()),
                                                p2(
                                                    PrimOp::ArrayGet,
                                                    var(src.array_data),
                                                    p2(PrimOp::Add, var(src.offset), i),
                                                ),
                                            ],
                                        )
                                    });
                                    let copy_arr_bwd = for_up(f, int(0), var(total), |_, i| {
                                        let rev =
                                            p2(PrimOp::Sub, p2(PrimOp::Sub, var(total), int(1)), i);
                                        prim(
                                            PrimOp::ArraySet,
                                            vec![
                                                var(dst.array_data),
                                                p2(PrimOp::Add, var(dst.offset), rev.clone()),
                                                p2(
                                                    PrimOp::ArrayGet,
                                                    var(src.array_data),
                                                    p2(PrimOp::Add, var(src.offset), rev),
                                                ),
                                            ],
                                        )
                                    });
                                    let bytes_copy = if_else(
                                        p2(PrimOp::Gt, var(dst.offset), var(src.offset)),
                                        copy_bytes_bwd,
                                        copy_bytes_fwd,
                                    );
                                    let arr_copy = if_else(
                                        p2(PrimOp::Gt, var(dst.offset), var(src.offset)),
                                        copy_arr_bwd,
                                        copy_arr_fwd,
                                    );
                                    if_else(
                                        ba_and(var(src.is_bytes), var(dst.is_bytes)),
                                        bytes_copy,
                                        if_else(
                                            ba_and(not(var(src.is_bytes)), not(var(dst.is_bytes))),
                                            arr_copy,
                                            invalid_arg("Bigarray.blit"),
                                        ),
                                    )
                                });
                                seq(
                                    f,
                                    vec![chk],
                                    if_else(get(same), copy, invalid_arg("Bigarray.blit")),
                                )
                            },
                        )
                    })
                })
            })
        })
    })
}

fn ba_fill(f: &mut Fresh, x: &[FrontendExpr]) -> FrontendExpr {
    bind(f, a(x, 0), |f, ba_v| {
        bind(f, a(x, 1), |f, val_v| {
            unpack_bigarray(f, var(ba_v), |f, ba| {
                bind(f, p1(PrimOp::ArrayLen, var(ba.dims)), |f, nd| {
                    let total_e = ba_product_range(f, ba.dims, int(0), var(nd));
                    bind(f, total_e, |f, total| {
                        let fill_bytes =
                            bind(f, p2(PrimOp::BitAnd, var(val_v), int(0xff)), |f, bval| {
                                for_up(f, int(0), var(total), |_, i| {
                                    prim(
                                        PrimOp::BytesSet,
                                        vec![
                                            var(ba.bytes_data),
                                            p2(PrimOp::Add, var(ba.offset), i),
                                            var(bval),
                                        ],
                                    )
                                })
                            });
                        let fill_arr = for_up(f, int(0), var(total), |_, i| {
                            prim(
                                PrimOp::ArraySet,
                                vec![
                                    var(ba.array_data),
                                    p2(PrimOp::Add, var(ba.offset), i),
                                    var(val_v),
                                ],
                            )
                        });
                        if_else(var(ba.is_bytes), fill_bytes, fill_arr)
                    })
                })
            })
        })
    })
}

fn ba_change_layout(f: &mut Fresh, x: &[FrontendExpr]) -> FrontendExpr {
    bind(f, a(x, 0), |f, ba_v| {
        bind(f, a(x, 1), |f, new_layout| {
            unpack_bigarray(f, var(ba_v), |f, ba| {
                let same_layout = p2(
                    PrimOp::Eq,
                    is_ba_fortran(ba.layout),
                    is_ba_fortran(new_layout),
                );
                let rev_dims = bind(f, p1(PrimOp::ArrayLen, var(ba.dims)), |f, nd| {
                    bind(f, p2(PrimOp::ArrayNew, var(nd), int(0)), |f, out| {
                        let cp = for_up(f, int(0), var(nd), |_, i| {
                            let src_i =
                                p2(PrimOp::Sub, p2(PrimOp::Sub, var(nd), int(1)), i.clone());
                            prim(
                                PrimOp::ArraySet,
                                vec![var(out), i, p2(PrimOp::ArrayGet, var(ba.dims), src_i)],
                            )
                        });
                        seq(f, vec![cp], var(out))
                    })
                });
                let changed = make_bigarray(
                    var(ba.is_bytes),
                    var(ba.kind),
                    var(new_layout),
                    rev_dims,
                    var(ba.offset),
                    var(ba.bytes_data),
                    var(ba.array_data),
                );
                if_else(same_layout, var(ba_v), changed)
            })
        })
    })
}

fn ba_reshape(f: &mut Fresh, x: &[FrontendExpr]) -> FrontendExpr {
    bind(f, a(x, 0), |f, ba_v| {
        bind(f, a(x, 1), |f, new_dims_in| {
            unpack_bigarray(f, var(ba_v), |f, ba| {
                bind(f, p1(PrimOp::ArrayLen, var(ba.dims)), |f, old_nd| {
                    bind(f, p1(PrimOp::ArrayLen, var(new_dims_in)), |f, new_nd| {
                        cell(f, bool_lit(false), |f, neg| {
                            let chk = for_up(f, int(0), var(new_nd), |_, i| {
                                if_else(
                                    p2(
                                        PrimOp::Lt,
                                        p2(PrimOp::ArrayGet, var(new_dims_in), i),
                                        int(0),
                                    ),
                                    set(neg, bool_lit(true)),
                                    unit(),
                                )
                            });
                            let old_total = ba_product_range(f, ba.dims, int(0), var(old_nd));
                            let new_total = ba_product_range(f, new_dims_in, int(0), var(new_nd));
                            let ok = ba_and(not(get(neg)), p2(PrimOp::Eq, old_total, new_total));
                            let body = make_bigarray(
                                var(ba.is_bytes),
                                var(ba.kind),
                                var(ba.layout),
                                ba_copy_dims(f, new_dims_in),
                                var(ba.offset),
                                var(ba.bytes_data),
                                var(ba.array_data),
                            );
                            seq(
                                f,
                                vec![chk],
                                if_else(ok, body, invalid_arg("Bigarray.reshape")),
                            )
                        })
                    })
                })
            })
        })
    })
}

fn bigstring_get_le(f: &mut Fresh, x: &[FrontendExpr], nbytes: usize, safe: bool) -> FrontendExpr {
    bind(f, a(x, 0), |f, ba_v| {
        bind(f, a(x, 1), |f, idx| {
            unpack_bigarray(f, var(ba_v), |_, ba| {
                let abs_idx = p2(PrimOp::Add, var(ba.offset), var(idx));
                let val = bytes_le_read_at(ba.bytes_data, abs_idx, nbytes);
                let op = if safe {
                    let len = p2(PrimOp::ArrayGet, var(ba.dims), int(0));
                    checked_range(var(idx), len, nbytes, val)
                } else {
                    val
                };
                if_else(var(ba.is_bytes), op, invalid_arg("Bigstring"))
            })
        })
    })
}

fn bigstring_set_le(f: &mut Fresh, x: &[FrontendExpr], nbytes: usize, safe: bool) -> FrontendExpr {
    bind(f, a(x, 0), |f, ba_v| {
        bind(f, a(x, 1), |f, idx| {
            bind(f, a(x, 2), |f, v| {
                unpack_bigarray(f, var(ba_v), |f, ba| {
                    let abs_idx = p2(PrimOp::Add, var(ba.offset), var(idx));
                    let write_seq = bytes_le_write_at(f, ba.bytes_data, abs_idx, v, nbytes);
                    let op = if safe {
                        let len = p2(PrimOp::ArrayGet, var(ba.dims), int(0));
                        checked_range(var(idx), len, nbytes, write_seq)
                    } else {
                        write_seq
                    };
                    if_else(var(ba.is_bytes), op, invalid_arg("Bigstring"))
                })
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

/// Write `s` to the standard output (ADR 0018).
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
pub(crate) fn compare_strings(f: &mut Fresh, x: &[FrontendExpr]) -> FrontendExpr {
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

/// A primitive that `src/mimoid_printf.ml` defines (ADR 0256).
fn printf_call(name: &str, x: &[FrontendExpr]) -> FrontendExpr {
    app(format!("{PRINTF}__{name}"), x.to_vec())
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

/// Write `s` to the channel `ch`, which is a file descriptor (ADR 0279).
fn put_to(f: &mut Fresh, ch: FrontendExpr, s: FrontendExpr) -> FrontendExpr {
    bind(f, s, |f, s| {
        let out = put(f, var(s));
        if_else(
            p2(PrimOp::Eq, ch, int(2)),
            app(PUT_STDERR, vec![var(s)]),
            out,
        )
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
        "caml_sys_exit" => |_, x| raise_predef(EXIT, vec![a(x, 0)]),
        "%makemutable" => |_, x| p1(P::RefNew, a(x, 0)),
        "%field0" | "%field0_immut" => |f, x| pair_field(f, a(x, 0), 0),
        "%field1" | "%field1_immut" => |f, x| pair_field(f, a(x, 0), 1),
        "%atomic_load" | "%atomic_load_loc" => |_, x| p1(P::RefGet, a(x, 0)),
        "%atomic_exchange_loc" => |f, x| {
            bind(f, p1(P::RefGet, a(x, 0)), |f, old| {
                seq(f, vec![p2(P::RefSet, a(x, 0), a(x, 1))], var(old))
            })
        },
        "%atomic_cas" | "%atomic_cas_loc" => |f, x| {
            let set = seq(f, vec![p2(P::RefSet, a(x, 0), a(x, 2))], bool_lit(true));
            if_else(
                compare::same(p1(P::RefGet, a(x, 0)), a(x, 1)),
                set,
                bool_lit(false),
            )
        },
        "%atomic_fetch_add_loc" => |f, x| {
            bind(f, p1(P::RefGet, a(x, 0)), |f, old| {
                let sum = p2(P::Add, var(old), a(x, 1));
                seq(f, vec![p2(P::RefSet, a(x, 0), sum)], var(old))
            })
        },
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
        // The comparisons (ADR 0286; `runtime/compare.c`).
        "%eq" => |_, x| compare::same(a(x, 0), a(x, 1)),
        "%noteq" => |_, x| compare::not_same(a(x, 0), a(x, 1)),
        "%equal" | "caml_equal" => |f, x| compare::operator(f, "=", a(x, 0), a(x, 1)),
        "%notequal" | "caml_notequal" => |f, x| compare::operator(f, "<>", a(x, 0), a(x, 1)),
        "%lessthan" | "caml_lessthan" => |f, x| compare::operator(f, "<", a(x, 0), a(x, 1)),
        "%greaterthan" | "caml_greaterthan" => |f, x| compare::operator(f, ">", a(x, 0), a(x, 1)),
        "%lessequal" | "caml_lessequal" => |f, x| compare::operator(f, "<=", a(x, 0), a(x, 1)),
        "%greaterequal" | "caml_greaterequal" => {
            |f, x| compare::operator(f, ">=", a(x, 0), a(x, 1))
        }
        "%compare" | "caml_compare" => |_, x| compare::total(a(x, 0), a(x, 1)),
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
        "caml_format_float" => |_, x| printf_call("format_float", x),
        "caml_hexstring_of_float" => |_, x| printf_call("convert_hex", x),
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
            let new = p1(P::BytesNew, a(x, 0));
            length_checked("Bytes.create", a(x, 0), MAX_STRING_LENGTH, new)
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
        "caml_make_vect" | "caml_array_make" | "caml_floatarray_make" => {
            |_, x| array_new_checked("Array.make", a(x, 0), a(x, 1))
        }
        "caml_make_float_vect" | "caml_floatarray_create" | "caml_array_create_float" => {
            |_, x| array_new_checked("Float.Array.create", a(x, 0), float_lit(0.0))
        }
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
        "caml_int64_float_of_bits" => |_, x| p1(P::BitsToFloat, a(x, 0)),
        "caml_int64_bits_of_float" => |_, x| p1(P::FloatToBits, a(x, 0)),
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
        // `Fun.protect` asks for it when its function raises.
        "caml_get_exception_raw_backtrace" => |_, _| p2(P::ArrayNew, int(0), int(0)),

        // Group 6: input and output (`runtime/io.c`): the host effect `rt_putstr` for the
        // standard output (ADR 0018), and `rt_hput_bytes` for the standard error (ADR 0279). A channel is its file descriptor.
        OPEN_OUT | "caml_ml_open_descriptor_in" => |_, x| a(x, 0),
        "caml_ml_output" | "caml_ml_output_bytes" => |f, x| {
            let (s, ofs, len) = (a(x, 1), a(x, 2), a(x, 3));
            let whole = if_else(
                p2(P::Eq, ofs.clone(), int(0)),
                p2(P::Eq, len.clone(), p1(P::StrLen, s.clone())),
                bool_lit(false),
            );
            let all = put_to(f, a(x, 0), s.clone());
            let part = put_to(f, a(x, 0), prim(P::StrSlice, vec![s, ofs, len]));
            if_else(whole, all, part)
        },
        "caml_ml_output_char" => |f, x| {
            let s = byte_string(f, a(x, 1));
            put_to(f, a(x, 0), s)
        },
        "caml_ml_flush" | "caml_ml_set_channel_name" | "caml_ml_set_binary_mode" => |_, _| unit(),
        "caml_ml_out_channels_list" => |_, _| make_con(TAG_NIL, "Nil", Vec::new()),

        // Group 7: Bigarray and Bigstring primitives (ADR 0081).
        "caml_ba_create" => ba_create,
        "caml_ba_num_dims" => {
            |f, x| unpack_bigarray(f, a(x, 0), |_, ba| p1(P::ArrayLen, var(ba.dims)))
        }
        "caml_ba_dim" => |f, x| {
            bind(f, a(x, 1), |f, dim_i| {
                unpack_bigarray(f, a(x, 0), |_, ba| {
                    checked(
                        var(dim_i),
                        p1(P::ArrayLen, var(ba.dims)),
                        p2(P::ArrayGet, var(ba.dims), var(dim_i)),
                    )
                })
            })
        },
        "%caml_ba_dim_1" => |f, x| {
            unpack_bigarray(f, a(x, 0), |_, ba| {
                checked(
                    int(0),
                    p1(P::ArrayLen, var(ba.dims)),
                    p2(P::ArrayGet, var(ba.dims), int(0)),
                )
            })
        },
        "%caml_ba_dim_2" => |f, x| {
            unpack_bigarray(f, a(x, 0), |_, ba| {
                checked(
                    int(1),
                    p1(P::ArrayLen, var(ba.dims)),
                    p2(P::ArrayGet, var(ba.dims), int(1)),
                )
            })
        },
        "%caml_ba_dim_3" => |f, x| {
            unpack_bigarray(f, a(x, 0), |_, ba| {
                checked(
                    int(2),
                    p1(P::ArrayLen, var(ba.dims)),
                    p2(P::ArrayGet, var(ba.dims), int(2)),
                )
            })
        },
        "caml_ba_kind" => |f, x| unpack_bigarray(f, a(x, 0), |_, ba| var(ba.kind)),
        "caml_ba_layout" => |f, x| unpack_bigarray(f, a(x, 0), |_, ba| var(ba.layout)),
        "%caml_ba_ref_1" | "caml_ba_get_1" => |f, x| ba_get_nd(f, x, 1, true),
        "%caml_ba_ref_2" | "caml_ba_get_2" => |f, x| ba_get_nd(f, x, 2, true),
        "%caml_ba_ref_3" | "caml_ba_get_3" => |f, x| ba_get_nd(f, x, 3, true),
        "%caml_ba_unsafe_ref_1" => |f, x| ba_get_nd(f, x, 1, false),
        "%caml_ba_unsafe_ref_2" => |f, x| ba_get_nd(f, x, 2, false),
        "%caml_ba_unsafe_ref_3" => |f, x| ba_get_nd(f, x, 3, false),
        "%caml_ba_set_1" | "caml_ba_set_1" => |f, x| ba_set_nd(f, x, 1, true),
        "%caml_ba_set_2" | "caml_ba_set_2" => |f, x| ba_set_nd(f, x, 2, true),
        "%caml_ba_set_3" | "caml_ba_set_3" => |f, x| ba_set_nd(f, x, 3, true),
        "%caml_ba_unsafe_set_1" => |f, x| ba_set_nd(f, x, 1, false),
        "%caml_ba_unsafe_set_2" => |f, x| ba_set_nd(f, x, 2, false),
        "%caml_ba_unsafe_set_3" => |f, x| ba_set_nd(f, x, 3, false),
        "caml_ba_get_generic" => |f, x| {
            bind(f, a(x, 0), |f, ba_v| {
                bind(f, a(x, 1), |f, idxs| {
                    unpack_bigarray(f, var(ba_v), |f, ba| {
                        ba_generic_linear(f, &ba, idxs, "index out of bounds", |f, lin| {
                            ba_read_linear(f, &ba, lin)
                        })
                    })
                })
            })
        },
        "caml_ba_set_generic" => |f, x| {
            bind(f, a(x, 0), |f, ba_v| {
                bind(f, a(x, 1), |f, idxs| {
                    bind(f, a(x, 2), |f, val_v| {
                        unpack_bigarray(f, var(ba_v), |f, ba| {
                            ba_generic_linear(f, &ba, idxs, "index out of bounds", |f, lin| {
                                ba_write_linear(f, &ba, lin, var(val_v))
                            })
                        })
                    })
                })
            })
        },
        "caml_ba_sub" => ba_sub,
        "caml_ba_slice" => ba_slice,
        "caml_ba_blit" => ba_blit,
        "caml_ba_fill" => ba_fill,
        "caml_ba_change_layout" => ba_change_layout,
        "caml_ba_reshape" => ba_reshape,
        "%caml_bigstring_get16" => |f, x| bigstring_get_le(f, x, 2, true),
        "%caml_bigstring_get16u" => |f, x| bigstring_get_le(f, x, 2, false),
        "%caml_bigstring_get32" => |f, x| bigstring_get_le(f, x, 4, true),
        "%caml_bigstring_get32u" => |f, x| bigstring_get_le(f, x, 4, false),
        "%caml_bigstring_get64" => |f, x| bigstring_get_le(f, x, 8, true),
        "%caml_bigstring_get64u" => |f, x| bigstring_get_le(f, x, 8, false),
        "%caml_bigstring_set16" => |f, x| bigstring_set_le(f, x, 2, true),
        "%caml_bigstring_set16u" => |f, x| bigstring_set_le(f, x, 2, false),
        "%caml_bigstring_set32" => |f, x| bigstring_set_le(f, x, 4, true),
        "%caml_bigstring_set32u" => |f, x| bigstring_set_le(f, x, 4, false),
        "%caml_bigstring_set64" => |f, x| bigstring_set_le(f, x, 8, true),
        "%caml_bigstring_set64u" => |f, x| bigstring_set_le(f, x, 8, false),
        _ => return None,
    };
    Some(b)
}
