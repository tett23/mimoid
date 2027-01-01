//! Strings of UTF-16 units, for the languages that count them (ADR 0321).
//!
//! A string has two bytes for each unit, the low one first. The lowering of such a language writes
//! the operations on strings as if they counted units, and [`convert`] gives them their meaning in
//! the whole program at once: no other string is in the program, so none is taken for the other
//! kind. The host reads and writes UTF-8, and only the functions here change a string on its way.

use crate::exact;
use crate::ir::{CtorRegistry, host_call};
use crate::ir::{
    Fresh, and, app, bind, cell, get, if_else, int, let_in, make_module, p1, p2, prim,
    rt_host_effect, rt_putstr, seq, set, simple_fn, str_lit, unit, var, visit_mut, while_loop,
};
use crate::utf8::{encode, encoded_len, for_chars};
use mimoid::frontend_ir::{
    CafDecl, FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendValType, InlineHint,
    PrimOp as P,
};
use std::collections::{BTreeMap, BTreeSet};

/// The start of the names of the functions here. No name of a source has it.
const PREFIX: &str = "__utf16_";

/// The string of the UTF-8 bytes of its argument.
pub const FROM_UTF8: &str = "__utf16_from_utf8";
/// The UTF-8 bytes of a string. A half of a surrogate pair without the other becomes the character
/// that the language writes for it.
pub const TO_UTF8: &str = "__utf16_to_utf8";
const LENGTH: &str = "__utf16_length";
const UNIT_AT: &str = "__utf16_unit_at";
const OF_UNIT: &str = "__utf16_of_unit";
const SLICE: &str = "__utf16_slice";
const OF_INT: &str = "__utf16_of_int";
const OF_EXACT: &str = "__utf16_of_exact";
const PUT: &str = "__utf16_put";
const PUT_ERROR: &str = "__utf16_put_error";
/// The first half of a pair that ends the output so far, or 0.
const PENDING: &str = "__utf16_pending";
const NEW_PENDING: &str = "__utf16_new_pending";

fn twice(e: FrontendExpr) -> FrontendExpr {
    p2(P::Shl, e, int(1))
}

fn half(e: FrontendExpr) -> FrontendExpr {
    p2(P::LShr, e, int(1))
}

fn next(e: FrontendExpr, n: i64) -> FrontendExpr {
    p2(P::Add, e, int(n))
}

/// Whether the variable `c` is in the 1024 units from `first`.
fn is_half(c: &str, first: i64) -> FrontendExpr {
    p2(P::Eq, p2(P::BitAnd, var(c), int(0xfc00)), int(first))
}

const HIGH: i64 = 0xd800;
const LOW: i64 = 0xdc00;

/// Write the unit `c` at the byte `at` of `buf`.
fn put_unit(buf: &str, at: FrontendExpr, c: FrontendExpr) -> Vec<FrontendExpr> {
    let put = |at, b| prim(P::BytesSet, vec![var(buf), at, b]);
    vec![
        put(at.clone(), p2(P::BitAnd, c.clone(), int(0xff))),
        put(next(at, 1), p2(P::LShr, c, int(8))),
    ]
}

/// The string with the bytes of `buf`, whose header is that of the other strings.
fn string_of(buf: &str) -> FrontendExpr {
    let len = p1(P::BytesLen, var(buf));
    prim(P::StrSlice, vec![var(buf), int(0), len])
}

fn from_utf8(f: &mut Fresh) -> FrontendExpr {
    let len = || p1(P::StrLen, var("s"));
    let is_pair = |c: &str| p2(P::Ge, var(c), int(0x1_0000));
    let count = cell(f, int(0), |f, n| {
        let each = for_chars(f, "s", int(0), len(), |_, c| {
            set(n, p2(P::Add, get(n), if_else(is_pair(c), int(4), int(2))))
        });
        seq(f, vec![each], get(n))
    });
    let fill = cell(f, int(0), |f, at| {
        let each = for_chars(f, "s", int(0), len(), |f, c| {
            let one = put_unit("buf", get(at), var(c));
            let one = seq(f, one, set(at, next(get(at), 2)));
            let above = p2(P::Sub, var(c), int(0x1_0000));
            let high = next(p2(P::LShr, above, int(10)), HIGH);
            let low = next(p2(P::BitAnd, var(c), int(0x3ff)), LOW);
            let mut both = put_unit("buf", get(at), high);
            both.extend(put_unit("buf", next(get(at), 2), low));
            let both = seq(f, both, set(at, next(get(at), 4)));
            if_else(is_pair(c), both, one)
        });
        seq(f, vec![each], string_of("buf"))
    });
    let_in(
        "size",
        count,
        let_in("buf", p1(P::BytesNew, var("size")), fill),
    )
}

/// Visit the characters of the string `s`, which has `n` units, with `step`. A half without the
/// other is `lone`.
fn for_pairs(
    f: &mut Fresh,
    lone: char,
    step: impl FnOnce(&mut Fresh, &str) -> FrontendExpr,
) -> FrontendExpr {
    let unit_at = |i: FrontendExpr| app(UNIT_AT, vec![var("s"), i]);
    cell(f, int(0), |f, i| {
        let has_next = p2(P::Lt, next(get(i), 1), var("n"));
        let second = if_else(has_next, unit_at(next(get(i), 1)), int(0));
        let is_pair = and(is_half("c", HIGH), is_half("d", LOW));
        let high = p2(P::Shl, p2(P::BitAnd, var("c"), int(0x3ff)), int(10));
        let low = p2(P::BitAnd, var("d"), int(0x3ff));
        let pair = next(p2(P::BitOr, high, low), 0x1_0000);
        let lone = int(i64::from(u32::from(lone)));
        let single = if_else(is_half("c", LOW), lone.clone(), var("c"));
        let single = if_else(is_half("c", HIGH), lone, single);
        let taken = if_else(var("pair"), int(2), int(1));
        let one = vec![step(f, "cp"), set(i, p2(P::Add, get(i), taken))];
        let one = seq(f, one, unit());
        let one = let_in("cp", if_else(var("pair"), pair, single), one);
        let one = let_in("pair", is_pair, one);
        let one = let_in("c", unit_at(get(i)), let_in("d", second, one));
        while_loop(p2(P::Lt, get(i), var("n")), one)
    })
}

fn to_utf8(f: &mut Fresh, lone: char) -> FrontendExpr {
    let count = cell(f, int(0), |f, n| {
        let each = for_pairs(f, lone, |_, c| set(n, p2(P::Add, get(n), encoded_len(c))));
        seq(f, vec![each], get(n))
    });
    let fill = cell(f, int(0), |f, at| {
        let each = for_pairs(f, lone, |f, c| {
            bind(f, get(at), |f, from| {
                let end = encode(f, "buf", from, c);
                set(at, end)
            })
        });
        seq(f, vec![each], var("buf"))
    });
    let body = let_in(
        "size",
        count,
        let_in("buf", p1(P::BytesNew, var("size")), fill),
    );
    let_in("n", app(LENGTH, vec![var("s")]), body)
}

/// Write a string. A first half at its end waits for the next string.
fn put(f: &mut Fresh) -> FrontendExpr {
    let unit_at = |i: FrontendExpr| app(UNIT_AT, vec![var("s"), i]);
    let pending = || app(PENDING, Vec::new());
    let keep = |c: FrontendExpr| p2(P::RefSet, pending(), c);
    let write = |s: FrontendExpr| rt_putstr(app(TO_UTF8, vec![s]));
    let last = p2(P::Sub, var("n"), int(1));
    let before = app(SLICE, vec![var("s"), int(0), last.clone()]);
    let cut = seq(f, vec![keep(var("c")), write(before)], unit());
    let whole = seq(f, vec![keep(int(0)), write(var("s"))], unit());
    let body = let_in("c", unit_at(last), if_else(is_half("c", HIGH), cut, whole));
    let body = if_else(p2(P::Eq, var("n"), int(0)), unit(), body);
    let body = let_in("n", app(LENGTH, vec![var("s")]), body);
    let joined = p2(P::Append, app(OF_UNIT, vec![var("p")]), var("given"));
    let joined = if_else(p2(P::Eq, var("p"), int(0)), var("given"), joined);
    let_in("p", p1(P::RefGet, pending()), let_in("s", joined, body))
}

/// The function `name` of this module.
fn function(name: &str, lone: char) -> Option<FrontendFunc> {
    let mut fresh = Fresh::with_prefix(format!("{name}_"));
    let f = &mut fresh;
    let (params, body): (&[&str], _) = match name {
        FROM_UTF8 => (&["s"], from_utf8(f)),
        TO_UTF8 => (&["s"], to_utf8(f, lone)),
        LENGTH => (&["s"], half(p1(P::StrLen, var("s")))),
        UNIT_AT => {
            let byte = |i| p2(P::StrByteAt, var("s"), i);
            let high = p2(P::Shl, byte(next(var("j"), 1)), int(8));
            let body = p2(P::BitOr, byte(var("j")), high);
            (&["s", "i"], let_in("j", twice(var("i")), body))
        }
        OF_UNIT => {
            let body = seq(f, put_unit("buf", int(0), var("c")), string_of("buf"));
            (&["c"], let_in("buf", p1(P::BytesNew, int(2)), body))
        }
        SLICE => {
            let args = vec![var("s"), twice(var("from")), twice(var("n"))];
            (&["s", "from", "n"], prim(P::StrSlice, args))
        }
        OF_INT => (&["n"], app(FROM_UTF8, vec![p1(P::IntToStr, var("n"))])),
        OF_EXACT => (&["n"], app(FROM_UTF8, vec![exact::to_decimal(var("n"))])),
        PUT => (&["given"], put(f)),
        PUT_ERROR => {
            let args = vec![int(2), var("t"), p1(P::BytesLen, var("t"))];
            let write = host_call(None, "rt_hput_bytes", args);
            (&["s"], let_in("t", app(TO_UTF8, vec![var("s")]), write))
        }
        // The body of a function that is computed once cannot make a cell itself (ADR 0162).
        PENDING => (&[], app(NEW_PENDING, Vec::new())),
        NEW_PENDING => (&[], p1(P::RefNew, int(0))),
        _ => return None,
    };
    let params = params.iter().map(|&p| p.to_owned()).collect();
    let mut func = simple_fn(name, false, params, body);
    if [LENGTH, UNIT_AT, SLICE].contains(&name) {
        func.inline_hint = InlineHint::Always;
    }
    Some(func)
}

/// The units of `text`, when their bytes are UTF-8 too, which only ASCII gives.
fn literal(text: &str) -> Option<FrontendExpr> {
    let units = || text.chars().flat_map(|c| [c, '\0']);
    text.is_ascii()
        .then(|| str_lit(units().collect::<String>()))
}

/// Give the operations on strings in `e` the meaning for units. `texts` has the functions of the
/// literals that are changed when the program runs.
fn convert_expr(e: &mut FrontendExpr, texts: &mut BTreeMap<String, String>) {
    visit_mut(e, &mut |e| match e {
        FrontendExpr::StrLit(text) => {
            *e = literal(text).unwrap_or_else(|| {
                let count = texts.len();
                let name = texts.entry(text.clone());
                let name = name.or_insert_with(|| format!("{PREFIX}text_{count}"));
                app(name.clone(), Vec::new())
            });
        }
        FrontendExpr::Prim { op, args, .. } => {
            let name = match op {
                P::StrLen => LENGTH,
                P::StrByteAt => UNIT_AT,
                P::StrSlice => SLICE,
                P::CharToStr => OF_UNIT,
                P::IntToStr => OF_INT,
                _ => return,
            };
            *e = app(name, std::mem::take(args));
        }
        FrontendExpr::BuiltinCall { name, args } if name == "__exact_to_decimal" => {
            *e = app(OF_EXACT, std::mem::take(args));
        }
        FrontendExpr::HostCall { op, args, .. } if op == "rt_putstr" => {
            *e = app(PUT, std::mem::take(args));
        }
        FrontendExpr::HostCall { op, args, .. } if op == "rt_hput_bytes" => {
            // The descriptor, the text and its length
            let text = args.swap_remove(1);
            *e = app(PUT_ERROR, vec![text]);
        }
        _ => {}
    });
}

/// Turn the strings of the program `mods` into strings of UTF-16 units. `lone` is the character
/// that the language writes for a half of a surrogate pair without the other.
pub fn convert(mods: &mut Vec<FrontendCoreModule>, source_lang: &str, lone: char) {
    let mut texts = BTreeMap::new();
    for f in mods.iter_mut().flat_map(|m| &mut m.funcs) {
        convert_expr(&mut f.body, &mut texts);
    }
    let caf = |func: &String| CafDecl {
        func: func.clone(),
        origin: None,
    };
    let cafs = texts.values().map(caf).collect();
    let funcs: Vec<_> = texts
        .into_iter()
        .map(|(text, name)| {
            let body = app(FROM_UTF8, vec![str_lit(text)]);
            simple_fn(name, false, Vec::new(), body)
        })
        .collect();
    if !funcs.is_empty() {
        let mut module = make_module(source_lang, CtorRegistry::new(), funcs);
        module.cafs = cafs;
        mods.push(module);
    }
    add_functions(mods, source_lang, lone);
}

/// Add the functions of this module that `mods` calls and does not have.
pub fn add_functions(mods: &mut Vec<FrontendCoreModule>, source_lang: &str, lone: char) {
    let mut called = Vec::new();
    let mut collect = |e: &mut FrontendExpr| {
        visit_mut(e, &mut |e| {
            if let FrontendExpr::App { func, .. } = e
                && func.starts_with(PREFIX)
            {
                called.push(func.clone());
            }
        });
        std::mem::take(&mut called)
    };
    let mut queue = Vec::new();
    let mut known = BTreeSet::new();
    for f in mods.iter_mut().flat_map(|m| &mut m.funcs) {
        known.insert(f.name.clone());
        queue.extend(collect(&mut f.body));
    }
    let mut funcs = Vec::new();
    while let Some(name) = queue.pop() {
        if known.contains(&name) {
            continue;
        }
        if let Some(mut f) = function(&name, lone) {
            queue.extend(collect(&mut f.body));
            funcs.push(f);
        }
        known.insert(name);
    }
    if funcs.is_empty() {
        return;
    }
    let has = |name: &str| funcs.iter().any(|f| f.name == name);
    let (has_pending, writes_errors) = (has(PENDING), has(PUT_ERROR));
    let mut module = make_module(source_lang, CtorRegistry::new(), funcs);
    if has_pending {
        module.cafs.push(CafDecl {
            func: PENDING.to_owned(),
            origin: None,
        });
    }
    if writes_errors {
        module.host_effects.push(put_error_effect());
    }
    mods.push(module);
}

/// The effect that writes the bytes of a string to a descriptor.
fn put_error_effect() -> mimoid::frontend_ir::FrontendHostEffect {
    let params = [
        FrontendValType::Scalar,
        FrontendValType::HeapPtr,
        FrontendValType::Scalar,
    ];
    rt_host_effect("rt_hput_bytes", &params)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::assert_e2e_wasm_and_native;
    use crate::ir::{bool_lit, make_mimoid_entry};

    #[test]
    fn adr0321_i3_every_scalar_value_comes_back_from_utf16() {
        let mut fresh = Fresh::with_prefix("t");
        let f = &mut fresh;
        // Whether `c` is not a scalar value, or comes back and has the right number of units.
        let end = encode(f, "buf", "zero", "c");
        let units = if_else(p2(P::Lt, var("c"), int(0x1_0000)), int(1), int(2));
        let has_units = p2(P::Eq, app(LENGTH, vec![var("u")]), units);
        let is_same = p2(P::StrEq, app(TO_UTF8, vec![var("u")]), var("s"));
        let check = let_in("u", app(FROM_UTF8, vec![var("s")]), and(has_units, is_same));
        let check = seq(f, vec![end], let_in("s", string_of("buf"), check));
        let check = let_in("buf", p1(P::BytesNew, encoded_len("c")), check);
        let is_surrogate = p2(P::Eq, p2(P::BitAnd, var("c"), int(!0x7ff)), int(0xd800));
        let check = let_in("zero", int(0), if_else(is_surrogate, bool_lit(true), check));
        let check = simple_fn("comes_back", false, vec!["c".to_owned()], check);
        let body = cell(f, int(0), |f, c| {
            cell(f, int(0), |f, good| {
                let ok = app("comes_back", vec![get(c)]);
                let count = set(good, p2(P::Add, get(good), if_else(ok, int(1), int(0))));
                let each = seq(f, vec![count], set(c, next(get(c), 1)));
                let all = while_loop(p2(P::Lt, get(c), int(0x11_0000)), each);
                seq(f, vec![all], rt_putstr(p1(P::IntToStr, get(good))))
            })
        });
        let main = simple_fn("test_main", true, Vec::new(), body);
        let funcs = vec![make_mimoid_entry("test_main"), main, check];
        let mut mods = vec![make_module("utf16", CtorRegistry::new(), funcs)];
        add_functions(&mut mods, "utf16", char::REPLACEMENT_CHARACTER);
        assert_e2e_wasm_and_native(&mods, &0x11_0000.to_string());
    }
}
