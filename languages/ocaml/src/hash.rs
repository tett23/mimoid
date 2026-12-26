//! `Hashtbl.hash` and `Obj.size` (ADR 0064): the functions that a program that calls them gets.
//!
//! The hash follows `runtime/hash.c` of ocaml/ocaml: it reads the value as the blocks and the
//! immediates that OCaml makes of it, so it needs the place of a constructor in its type and
//! the order in which a record declares its fields. A value whose parts OCaml would hold in a
//! way that the types here do not tell stops the program.

use crate::compare::{KINDS, Kind, UsedCtor, alt};
use mimoid::frontend_ir::{FrontendAlt, FrontendCoreModule, FrontendExpr, FrontendFunc, PrimOp};
use mimoid_lang_common::ir::{
    CtorRegistry, Fresh, app, bool_lit, case_expr, if_else, int, let_in, make_module, p1, p2, prim,
    seq, simple_fn, unit, unsupported, var,
};
use mimoid_lang_common::lazy_value::{self, LAZY};
use std::collections::{BTreeMap, BTreeSet};

/// `caml_hash count limit seed x`.
pub(crate) const HASH: &str = "Mimoid_hash__hash";
/// `caml_string_hash seed s`.
pub(crate) const HASH_STRING: &str = "Mimoid_hash__hash_string";
/// `caml_hash` of an `int32`, and of an `int64` or a `nativeint`, which are integers here.
pub(crate) const HASH_INT32: &str = "Mimoid_hash__hash_int32";
pub(crate) const HASH_INT64: &str = "Mimoid_hash__hash_int64";
pub(crate) const HASH_NATIVEINT: &str = "Mimoid_hash__hash_nativeint";
/// `Obj.size x`.
pub(crate) const SIZE: &str = "Mimoid_hash__size";

const MIX: &str = "Mimoid_hash__mix";
const MIX_INT: &str = "Mimoid_hash__mix_int";
const MIX_FLOAT: &str = "Mimoid_hash__mix_float";
const MIX_TEXT: &str = "Mimoid_hash__mix_text";
const MIX_WORDS: &str = "Mimoid_hash__mix_words";
const FINAL: &str = "Mimoid_hash__final";
const PUSH: &str = "Mimoid_hash__push";
const VISIT: &str = "Mimoid_hash__visit";
const RUN: &str = "Mimoid_hash__run";
const PUSH_ITEMS: &str = "Mimoid_hash__push_items";
const FLOAT_ITEMS: &str = "Mimoid_hash__float_items";

/// Starts the line of a constructor or a record: how OCaml holds it. A constructor is
/// `<tag> <place> <number of arguments> <parts>`, then the tag of its record, and a record `<tag> <floats> <field>..` in the
/// order written, where a field that holds a cell ends with [`CELL`].
pub(crate) const HELD_CTOR: &str = "hc";
pub(crate) const HELD_RECORD: &str = "hr";
pub(crate) const CELL: char = '!';

/// Where the arguments of a constructor are in its value here.
pub(crate) const PARTS_EACH: &str = "each";
pub(crate) const PARTS_TUPLE: &str = "tuple";
pub(crate) const PARTS_RECORD: &str = "record";
/// The type is `[@@unboxed]`: a value is that of its argument.
pub(crate) const PARTS_NONE: &str = "none";

/// Whether OCaml holds the record as a flat array of floats when all fields are floats.
pub(crate) const FLAT: &str = "flat";
pub(crate) const NOT_FLAT: &str = "boxed";
pub(crate) const MAY_BE_FLAT: &str = "either";
/// The type is `[@@unboxed]`.
pub(crate) const NO_BLOCK: &str = "none";

/// The slots of the state: the hash, the number of meaningful values left, the end of the queue
/// and its largest length. The queue follows.
const H: i64 = 0;
const NUM: i64 = 1;
const END: i64 = 2;
const LIMIT: i64 = 3;
const QUEUE: i64 = 4;

const QUEUE_MAX: i64 = 256;
const LOW_32: i64 = 0xffff_ffff;

/// How OCaml holds a constructor.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Held {
    place: i64,
    arity: usize,
    parts: String,
    record: Option<u32>,
}

/// How OCaml holds a record.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct HeldRecord {
    floats: String,
    fields: Vec<String>,
}

#[derive(Default)]
struct Shapes {
    ctors: BTreeMap<u32, BTreeSet<Held>>,
    records: BTreeMap<u32, BTreeSet<HeldRecord>>,
    cells: BTreeSet<(u32, String)>,
}

impl Shapes {
    fn read(types: &BTreeSet<String>) -> Self {
        let mut out = Self::default();
        for line in types {
            let mut parts = line.split(' ');
            let kind = parts.next();
            let Some(tag) = parts.next().and_then(|t| t.parse().ok()) else {
                continue;
            };
            match kind {
                Some(HELD_CTOR) => {
                    let (place, arity) = (parts.next(), parts.next());
                    if let Some(place) = place.and_then(|p| p.parse().ok())
                        && let Some(arity) = arity.and_then(|a| a.parse().ok())
                        && let Some(held) = parts.next()
                    {
                        let held = Held {
                            place,
                            arity,
                            parts: held.to_owned(),
                            record: parts.next().and_then(|t| t.parse().ok()),
                        };
                        out.ctors.entry(tag).or_default().insert(held);
                    }
                }
                Some(HELD_RECORD) => {
                    let floats = parts.next().unwrap_or(MAY_BE_FLAT).to_owned();
                    let mut fields = Vec::new();
                    for f in parts {
                        let name = f.trim_end_matches(CELL);
                        if name.len() < f.len() {
                            out.cells.insert((tag, name.to_owned()));
                        }
                        fields.push(name.to_owned());
                    }
                    let held = HeldRecord { floats, fields };
                    out.records.entry(tag).or_default().insert(held);
                }
                _ => {}
            }
        }
        out
    }
}

/// The parts of a value that OCaml holds in one block, or why they are not known.
enum Block {
    /// The tag and the fields.
    Fields(i64, Vec<FrontendExpr>),
    /// Fields that OCaml holds as floats without a block each, when all of them are floats.
    Flat(Vec<FrontendExpr>),
    /// The same, if the type says so, which it does not tell.
    MayBeFlat(Vec<FrontendExpr>),
    Immediate(i64),
    /// The value of the only argument.
    Same(FrontendExpr),
    Unknown(String),
}

/// The only member of `all`.
fn only<T: Ord>(all: Option<&BTreeSet<T>>) -> Option<&T> {
    let all = all?;
    all.first().filter(|_| all.len() == 1)
}

struct Values<'a> {
    ctors: &'a [UsedCtor],
    shapes: Shapes,
    is_library_cell: &'a dyn Fn(&str, &str) -> bool,
}

impl Values<'_> {
    fn is_cell(&self, c: &UsedCtor, field: &str) -> bool {
        self.shapes.cells.contains(&(c.tag, field.to_owned()))
            || (self.is_library_cell)(&c.name, field)
    }

    /// The fields of the record `c`, whose parts here are `xs`, in the order of its type.
    fn record_fields(&self, c: &UsedCtor, held: &HeldRecord, xs: &[String]) -> Vec<FrontendExpr> {
        let mut names: Vec<&String> = held.fields.iter().collect();
        names.sort();
        let at = |f: &String| names.iter().position(|n| *n == f).unwrap_or(0);
        let part = |f: &String| {
            let x = var(&xs[at(f)]);
            if self.is_cell(c, f) {
                p1(PrimOp::RefGet, x)
            } else {
                x
            }
        };
        held.fields.iter().map(part).collect()
    }

    /// Read the constructor `c`, whose parts are `xs`, and give what OCaml holds to `then`.
    fn block(
        &self,
        f: &mut Fresh,
        c: &UsedCtor,
        xs: &[String],
        then: &mut dyn FnMut(&mut Fresh, Block) -> FrontendExpr,
    ) -> FrontendExpr {
        let known = match (c.name.as_str(), xs) {
            ("None" | "Nil", []) => Some(Block::Immediate(0)),
            ("Some" | "_Cons", _) => Some(Block::Fields(0, xs.iter().map(var).collect())),
            _ if crate::lower::tuple_key(xs.len()) == (c.tag, c.name.clone()) => {
                Some(Block::Fields(0, xs.iter().map(var).collect()))
            }
            _ => None,
        };
        if let Some(block) = known {
            return then(f, block);
        }
        if let Some(all) = self.shapes.records.get(&c.tag) {
            let Some(held) = only(Some(all)).filter(|h| h.fields.len() == xs.len()) else {
                let text = "a record that several types declare".to_owned();
                return then(f, Block::Unknown(text));
            };
            let fields = self.record_fields(c, held, xs);
            let block = match held.floats.as_str() {
                NO_BLOCK => Block::Same(fields.into_iter().next().unwrap_or_else(unit)),
                FLAT => Block::Flat(fields),
                NOT_FLAT => Block::Fields(0, fields),
                _ => Block::MayBeFlat(fields),
            };
            return then(f, block);
        }
        let unknown = |why: &str| Block::Unknown(format!("the constructor `{}`{why}", c.name));
        let Some(held) = only(self.shapes.ctors.get(&c.tag)) else {
            let several = self.shapes.ctors.contains_key(&c.tag);
            let why = if several {
                " that several types declare"
            } else {
                ""
            };
            return then(f, unknown(why));
        };
        let each = || xs.iter().map(var).collect();
        match held.parts.as_str() {
            PARTS_EACH if held.arity == 0 => then(f, Block::Immediate(held.place)),
            PARTS_EACH => then(f, Block::Fields(held.place, each())),
            PARTS_NONE => then(f, Block::Same(var(&xs[0]))),
            parts => {
                // The only part holds the arguments.
                let is_inner = |i: &&UsedCtor| {
                    if parts == PARTS_TUPLE {
                        crate::lower::tuple_key(held.arity) == (i.tag, i.name.clone())
                    } else {
                        held.record == Some(i.tag)
                            && only(self.shapes.records.get(&i.tag))
                                .is_some_and(|h| h.fields.len() == i.arity)
                    }
                };
                let mut alts = Vec::new();
                for inner in self.ctors.iter().filter(is_inner) {
                    let ys: Vec<String> = (0..inner.arity).map(|_| f.fresh("_y")).collect();
                    let record = only(self.shapes.records.get(&inner.tag));
                    let fields = match record.filter(|_| parts == PARTS_RECORD) {
                        Some(record) => self.record_fields(inner, record, &ys),
                        None => ys.iter().map(var).collect(),
                    };
                    let body = then(f, Block::Fields(held.place, fields));
                    alts.push(alt(inner.tag, &inner.name, ys, body));
                }
                let other = then(f, unknown(" with a record that several types declare"));
                if alts.is_empty() {
                    other
                } else {
                    case_expr(var(&xs[0]), alts, Some(other))
                }
            }
        }
    }

    /// Give what OCaml holds for the constructor `x` to `then`.
    fn case(
        &self,
        f: &mut Fresh,
        x: &str,
        then: &mut dyn FnMut(&mut Fresh, Block) -> FrontendExpr,
    ) -> FrontendExpr {
        let mut alts = Vec::new();
        for c in self.ctors.iter().filter(|c| c.name != LAZY) {
            let xs: Vec<String> = (0..c.arity).map(|_| f.fresh("_x")).collect();
            let body = self.block(f, c, &xs, then);
            alts.push(alt(c.tag, &c.name, xs, body));
        }
        let other = then(f, Block::Unknown("this value".to_owned()));
        if alts.is_empty() {
            other
        } else {
            case_expr(var(x), alts, Some(other))
        }
    }
}

fn low_32(e: FrontendExpr) -> FrontendExpr {
    p2(PrimOp::BitAnd, e, int(LOW_32))
}

fn xor(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    p2(PrimOp::BitXor, a, b)
}

fn shr(a: FrontendExpr, n: i64) -> FrontendExpr {
    p2(PrimOp::LShr, a, int(n))
}

/// The 32 bits of `x` turned left by `n`.
fn rotate(x: &str, n: i64) -> FrontendExpr {
    let high = low_32(p2(PrimOp::Shl, var(x), int(n)));
    p2(PrimOp::BitOr, high, shr(var(x), 32 - n))
}

fn times(a: FrontendExpr, n: i64) -> FrontendExpr {
    low_32(p2(PrimOp::Mul, a, int(n)))
}

fn slot(i: i64) -> FrontendExpr {
    p2(PrimOp::ArrayGet, var("s"), int(i))
}

fn set_slot(i: FrontendExpr, v: FrontendExpr) -> FrontendExpr {
    prim(PrimOp::ArraySet, vec![var("s"), i, v])
}

fn names(all: &[&str]) -> Vec<String> {
    all.iter().map(|n| (*n).to_owned()).collect()
}

/// `n = (d >> 32) ^ (d >> 63) ^ d`, where `>>` keeps the sign.
fn fold_64(d: &str) -> FrontendExpr {
    let half = |n: i64| p2(PrimOp::AShr, var(d), int(n));
    low_32(xor(xor(half(32), half(63)), var(d)))
}

/// The functions that change a hash, which do not depend on the program.
fn push_mixing(funcs: &mut Vec<FrontendFunc>) {
    let mut add = |name: &str, params: &[&str], body| {
        funcs.push(simple_fn(name, true, names(params), body));
    };
    add(
        MIX,
        &["h", "d"],
        let_in(
            "a",
            times(low_32(var("d")), 0xcc9e_2d51),
            let_in(
                "b",
                times(rotate("a", 15), 0x1b87_3593),
                let_in(
                    "c",
                    xor(var("h"), var("b")),
                    low_32(p2(
                        PrimOp::Add,
                        p2(PrimOp::Mul, rotate("c", 13), int(5)),
                        int(0xe654_6b64),
                    )),
                ),
            ),
        ),
    );
    add(
        FINAL,
        &["h"],
        let_in(
            "a",
            times(xor(var("h"), shr(var("h"), 16)), 0x85eb_ca6b),
            let_in(
                "b",
                times(xor(var("a"), shr(var("a"), 13)), 0xc2b2_ae35),
                p2(
                    PrimOp::BitAnd,
                    xor(var("b"), shr(var("b"), 16)),
                    int(0x3fff_ffff),
                ),
            ),
        ),
    );
    // The word of an integer has a bit after it.
    let word = p2(PrimOp::BitOr, p2(PrimOp::Shl, var("n"), int(1)), int(1));
    add(
        MIX_INT,
        &["h", "n"],
        let_in("d", word, app(MIX, vec![var("h"), fold_64("d")])),
    );
    let halves = |bits: &str| {
        let low = app(MIX, vec![var("h"), low_32(var(bits))]);
        app(MIX, vec![low, shr(var(bits), 32)])
    };
    let bits = if_else(
        p2(PrimOp::FNe, var("x"), var("x")),
        int(0x7ff0_0000_0000_0001),
        if_else(
            p2(
                PrimOp::FEq,
                var("x"),
                mimoid_lang_common::ir::float_lit(0.0),
            ),
            int(0),
            p1(PrimOp::FloatToBits, var("x")),
        ),
    );
    add(MIX_FLOAT, &["h", "x"], let_in("b", bits, halves("b")));

    // The words of four bytes from `i`, then what is left.
    let byte = |k: i64| {
        let at = p2(PrimOp::Add, var("i"), int(k));
        let b = p2(PrimOp::BytesGet, var("t"), at);
        p2(PrimOp::Shl, b, int(8 * k))
    };
    let bytes = |n: i64| {
        let first = byte(0);
        (1..n).fold(first, |w, k| p2(PrimOp::BitOr, w, byte(k)))
    };
    let left = || p2(PrimOp::Sub, var("n"), var("i"));
    let is_left = |k: i64| p2(PrimOp::Eq, left(), int(k));
    let mixed = |n: i64| app(MIX, vec![var("h"), bytes(n)]);
    let next = p2(PrimOp::Add, var("i"), int(4));
    add(
        MIX_WORDS,
        &["h", "t", "i", "n"],
        if_else(
            p2(PrimOp::Ge, left(), int(4)),
            app(MIX_WORDS, vec![mixed(4), var("t"), next, var("n")]),
            if_else(
                is_left(0),
                var("h"),
                if_else(
                    is_left(1),
                    mixed(1),
                    if_else(is_left(2), mixed(2), mixed(3)),
                ),
            ),
        ),
    );
    let words = app(MIX_WORDS, vec![var("h"), var("t"), int(0), var("n")]);
    add(
        MIX_TEXT,
        &["h", "t"],
        let_in(
            "n",
            p1(PrimOp::StrLen, var("t")),
            xor(words, low_32(var("n"))),
        ),
    );
    add(
        HASH_STRING,
        &["seed", "t"],
        app(
            FINAL,
            vec![app(MIX_TEXT, vec![low_32(var("seed")), var("t")])],
        ),
    );
    // The hash of a custom block is a number of 32 bits.
    let halves = xor(p2(PrimOp::AShr, var("x"), int(32)), var("x"));
    for (name, own) in [
        (HASH_INT32, var("x")),
        (HASH_INT64, halves),
        (HASH_NATIVEINT, fold_64("x")),
    ] {
        let mixed = app(MIX, vec![low_32(var("seed")), low_32(own)]);
        let counted = if_else(
            p2(PrimOp::Gt, var("count"), int(0)),
            mixed,
            low_32(var("seed")),
        );
        add(
            name,
            &["count", "limit", "seed", "x"],
            app(FINAL, vec![counted]),
        );
    }
}

fn push_hash(values: &Values<'_>, f: &mut Fresh, funcs: &mut Vec<FrontendFunc>) {
    let mut add = |name: &str, params: &[&str], body| {
        funcs.push(simple_fn(name, true, names(params), body));
    };
    let stop = |f: &mut Fresh, what: &str| unsupported(f, &format!("the hash of {what}"));
    // Take a value into account, and count it.
    let count = |f: &mut Fresh, h: FrontendExpr| {
        let less = p2(PrimOp::Sub, slot(NUM), int(1));
        seq(f, vec![set_slot(int(H), h)], set_slot(int(NUM), less))
    };
    let mix_header = |size: FrontendExpr, tag: i64| {
        let header = p2(PrimOp::BitOr, p2(PrimOp::Shl, size, int(10)), int(tag));
        set_slot(int(H), app(MIX, vec![slot(H), header]))
    };
    let state = || var("s");

    add(
        PUSH,
        &["s", "x"],
        let_in(
            "e",
            slot(END),
            if_else(
                p2(PrimOp::Ge, var("e"), slot(LIMIT)),
                unit(),
                seq(
                    f,
                    vec![set_slot(p2(PrimOp::Add, var("e"), int(QUEUE)), var("x"))],
                    set_slot(int(END), p2(PrimOp::Add, var("e"), int(1))),
                ),
            ),
        ),
    );
    let item = || p2(PrimOp::ArrayGet, var("a"), var("i"));
    let is_last = || p2(PrimOp::Ge, var("i"), p1(PrimOp::ArrayLen, var("a")));
    let next = || p2(PrimOp::Add, var("i"), int(1));
    let is_full = p2(PrimOp::Ge, slot(END), slot(LIMIT));
    add(
        PUSH_ITEMS,
        &["s", "a", "i"],
        if_else(
            if_else(is_last(), bool_lit(true), is_full),
            unit(),
            seq(
                f,
                vec![app(PUSH, vec![state(), item()])],
                app(PUSH_ITEMS, vec![state(), var("a"), next()]),
            ),
        ),
    );
    let is_done = p2(PrimOp::Le, slot(NUM), int(0));
    let mixed = app(MIX_FLOAT, vec![slot(H), item()]);
    let mixed = count(f, mixed);
    add(
        FLOAT_ITEMS,
        &["s", "a", "i"],
        if_else(
            if_else(is_last(), bool_lit(true), is_done),
            unit(),
            seq(
                f,
                vec![mixed],
                app(FLOAT_ITEMS, vec![state(), var("a"), next()]),
            ),
        ),
    );

    let push_fields = |f: &mut Fresh, tag: i64, fields: Vec<FrontendExpr>| {
        let size = i64::try_from(fields.len()).unwrap_or(i64::MAX);
        let mut steps = vec![mix_header(int(size), tag)];
        steps.extend(fields.into_iter().map(|x| app(PUSH, vec![var("s"), x])));
        seq(f, steps, unit())
    };
    let float_fields = |f: &mut Fresh, fields: Vec<FrontendExpr>| {
        fields.into_iter().rev().fold(unit(), |rest, x| {
            let mixed = count(f, app(MIX_FLOAT, vec![slot(H), x]));
            let more = p2(PrimOp::Gt, slot(NUM), int(0));
            if_else(more, seq(f, vec![mixed], rest), unit())
        })
    };
    let constructor = values.case(f, "x", &mut |f, block| match block {
        Block::Fields(tag, fields) => push_fields(f, tag, fields),
        Block::Immediate(n) => {
            let mixed = app(MIX_INT, vec![slot(H), int(n)]);
            count(f, mixed)
        }
        Block::Same(x) => app(VISIT, vec![var("s"), x]),
        Block::Unknown(what) => stop(f, &what),
        Block::Flat(fields) => float_fields(f, fields),
        Block::MayBeFlat(fields) => {
            let xs: Vec<String> = fields.iter().map(|_| f.fresh("_f")).collect();
            let of_names = |xs: &[String]| xs.iter().map(var).collect::<Vec<_>>();
            let boxed = push_fields(f, 0, of_names(&xs));
            let unknown = stop(f, "a record of floats whose type has no `float`");
            let body = xs.iter().rev().fold(unknown, |all, x| {
                if_else(is_kind(f, var(x), &[Kind::Float]), all, boxed.clone())
            });
            xs.into_iter()
                .zip(fields)
                .rev()
                .fold(body, |body, (x, e)| let_in(x, e, body))
        }
    });
    let lazy_parts = values.ctors.iter().find(|c| c.name == LAZY).map(|c| {
        let value = lazy_value::force_keeping_errors(f, var("x"));
        let body = if_else(
            lazy_value::is_known(f, var("x")),
            app(VISIT, vec![state(), value]),
            stop(f, "a lazy value that is not known"),
        );
        let parts = (0..c.arity).map(|_| f.fresh("_u")).collect();
        alt(c.tag, &c.name, parts, body)
    });
    let constructor = match lazy_parts {
        Some(lazy) => case_expr(var("x"), vec![lazy], Some(constructor)),
        None => constructor,
    };
    let is_floats = let_in(
        "n",
        p1(PrimOp::ArrayLen, var("x")),
        if_else(
            p2(PrimOp::Eq, var("n"), int(0)),
            bool_lit(false),
            is_kind(f, p2(PrimOp::ArrayGet, var("x"), int(0)), &[Kind::Float]),
        ),
    );
    let items = seq(
        f,
        vec![mix_header(p1(PrimOp::ArrayLen, var("x")), 0)],
        app(PUSH_ITEMS, vec![state(), var("x"), int(0)]),
    );
    let array = if_else(
        is_floats,
        app(FLOAT_ITEMS, vec![state(), var("x"), int(0)]),
        items,
    );
    let mix = |g: &str| app(g, vec![slot(H), var("x")]);
    // Only an `int64` or a `nativeint` does not fit in the word of an integer.
    let wide = xor(p2(PrimOp::AShr, var("x"), int(32)), var("x"));
    let wide = count(f, app(MIX, vec![slot(H), low_32(wide)]));
    let cell = p1(PrimOp::RefGet, var("x"));
    let of_kinds = [
        (Kind::Int, wide),
        (Kind::Float, count(f, mix(MIX_FLOAT))),
        (Kind::Text, count(f, mix(MIX_TEXT))),
        (Kind::Array, array),
        (Kind::Ref, push_fields(f, 0, vec![cell])),
        (Kind::Functional, stop(f, "a function")),
    ];
    let small = count(f, mix(MIX_INT));
    add(
        VISIT,
        &["s", "x"],
        if_else(
            p1(PrimOp::ExactIsSmall, var("x")),
            small,
            by_kind(of_kinds.into(), constructor),
        ),
    );

    let visited = app(
        VISIT,
        vec![
            state(),
            p2(
                PrimOp::ArrayGet,
                state(),
                p2(PrimOp::Add, var("i"), int(QUEUE)),
            ),
        ],
    );
    let more = if_else(
        p2(PrimOp::Lt, var("i"), slot(END)),
        p2(PrimOp::Gt, slot(NUM), int(0)),
        bool_lit(false),
    );
    add(
        RUN,
        &["s", "i"],
        if_else(
            more,
            seq(f, vec![visited], app(RUN, vec![state(), next()])),
            app(FINAL, vec![slot(H)]),
        ),
    );
    let is_range = if_else(
        p2(PrimOp::Lt, var("limit"), int(0)),
        bool_lit(false),
        p2(PrimOp::Le, var("limit"), int(QUEUE_MAX)),
    );
    let start = seq(
        f,
        vec![
            set_slot(int(NUM), var("count")),
            set_slot(int(END), int(1)),
            set_slot(int(LIMIT), var("z")),
            set_slot(int(QUEUE), var("x")),
        ],
        app(RUN, vec![state(), int(0)]),
    );
    let size = p2(PrimOp::Add, var("z"), int(QUEUE + 1));
    let new = p2(PrimOp::ArrayNew, size, low_32(var("seed")));
    add(
        HASH,
        &["count", "limit", "seed", "x"],
        let_in(
            "z",
            if_else(is_range, var("limit"), int(QUEUE_MAX)),
            let_in("s", new, start),
        ),
    );
}

/// The alternative of `x` by the tag of its header.
fn by_kind(of: Vec<(Kind, FrontendExpr)>, constructor: FrontendExpr) -> FrontendExpr {
    let mut alts: Vec<FrontendAlt> = Vec::new();
    for (kind, e) in of {
        for (name, tag, _) in KINDS.iter().filter(|(_, _, k)| *k as i64 == kind as i64) {
            alts.push(alt(*tag, name, Vec::new(), e.clone()));
        }
    }
    case_expr(var("x"), alts, Some(constructor))
}

/// Whether `e` is one of `kinds`.
fn is_kind(f: &mut Fresh, e: FrontendExpr, kinds: &[Kind]) -> FrontendExpr {
    let x = f.fresh("_k");
    let is = |k: Kind| kinds.iter().any(|w| *w as i64 == k as i64);
    let alts = KINDS
        .iter()
        .filter(|(_, _, k)| is(*k))
        .map(|(name, tag, _)| alt(*tag, name, Vec::new(), bool_lit(true)))
        .collect();
    let body = if_else(
        p1(PrimOp::ExactIsSmall, var(&x)),
        bool_lit(false),
        case_expr(var(&x), alts, Some(bool_lit(false))),
    );
    let_in(x, e, body)
}

fn push_size(values: &Values<'_>, f: &mut Fresh, funcs: &mut Vec<FrontendFunc>) {
    let stop = |f: &mut Fresh, what: &str| unsupported(f, &format!("the size of {what}"));
    let constructor = values.case(f, "x", &mut |f, block| match block {
        Block::Fields(_, fields) | Block::Flat(fields) | Block::MayBeFlat(fields) => {
            int(i64::try_from(fields.len()).unwrap_or(i64::MAX))
        }
        Block::Same(x) => app(SIZE, vec![x]),
        Block::Immediate(_) => stop(f, "a constructor without arguments"),
        Block::Unknown(what) => stop(f, &what),
    });
    // The words of a string end with one that says how much of it is used.
    let words = p2(PrimOp::LShr, p1(PrimOp::StrLen, var("x")), int(3));
    let of_kinds = vec![
        (Kind::Int, stop(f, "an integer")),
        (Kind::Float, int(1)),
        (Kind::Text, p2(PrimOp::Add, words, int(1))),
        (Kind::Array, p1(PrimOp::ArrayLen, var("x"))),
        (Kind::Ref, int(1)),
        (Kind::Functional, stop(f, "a function")),
    ];
    let body = if_else(
        p1(PrimOp::ExactIsSmall, var("x")),
        stop(f, "an integer"),
        by_kind(of_kinds, constructor),
    );
    funcs.push(simple_fn(SIZE, true, names(&["x"]), body));
}

/// Whether `name` is a function of this module that a program calls.
pub(crate) fn is_function(name: &str) -> bool {
    [
        HASH,
        HASH_STRING,
        HASH_INT32,
        HASH_INT64,
        HASH_NATIVEINT,
        SIZE,
    ]
    .contains(&name)
}

/// The module of the functions for the calls of `called`. `types` are the lines of the types.
pub(crate) fn module(
    called: &BTreeSet<String>,
    ctors: &[UsedCtor],
    types: &BTreeSet<String>,
    is_library_cell: &dyn Fn(&str, &str) -> bool,
) -> FrontendCoreModule {
    let mut f = Fresh::with_prefix("Mimoid_hash__");
    let mut registry = CtorRegistry::new();
    for c in ctors {
        registry.register_fixed(c.name.clone(), c.tag, c.arity);
    }
    lazy_value::register(&mut registry);
    for (name, tag, _) in KINDS {
        registry.register_fixed(name, tag, 0);
    }
    let values = Values {
        ctors,
        shapes: Shapes::read(types),
        is_library_cell,
    };
    let mut funcs = Vec::new();
    if called.iter().any(|name| name != SIZE) {
        push_mixing(&mut funcs);
    }
    if called.contains(HASH) {
        push_hash(&values, &mut f, &mut funcs);
    }
    if called.contains(SIZE) {
        push_size(&values, &mut f, &mut funcs);
    }
    make_module("ocaml", registry, funcs)
}
