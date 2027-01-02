//! Comparison by structure (ADR 0286): the functions that a program that compares values gets,
//! and the expressions that call them.

use crate::externs;
use mimoid::frontend_ir::{FrontendAlt, FrontendCoreModule, FrontendExpr, PrimOp};
use mimoid::mssa::{
    TAG_BOXED_F64, TAG_BOXED_I64, TAG_BYTEARRAY, TAG_MUTARRAY, TAG_MUTREF, TAG_THUNK,
};
use mimoid_lang_common::ir::{
    CtorRegistry, Fresh, app, bool_lit, case_expr, float_lit, if_else, int, let_in, make_module,
    p1, p2, prim, simple_fn, try_catch, unsupported, var,
};
use mimoid_lang_common::lazy_value::{self, LAZY};
use std::collections::{BTreeMap, BTreeSet};

/// The total order: `-1`, `0` or `1`.
const COMPARE: &str = "Mimoid_compare__compare";
/// The order in which `nan` is not ordered: `-1`, `0`, `1`, `2` when there is no order, or
/// [`DIFFERS`].
const ORDER: &str = "Mimoid_compare__order";
/// `==` for two values.
const SAME: &str = "Mimoid_compare__same";
pub(crate) const OBJ_SIZE: &str = "Mimoid_compare__obj_size";
pub(crate) const HASH: &str = "Mimoid_compare__hash";
pub(crate) const STRING_HASH: &str = "Mimoid_compare__string_hash";
const KIND: &str = "Mimoid_compare__kind";
const RANK: &str = "Mimoid_compare__rank";
const CONSTANT: &str = "Mimoid_compare__constant";
const HASH_MIX: &str = "Mimoid_compare__hash_mix";
const HASH_FINAL: &str = "Mimoid_compare__hash_final";
const HASH_INT: &str = "Mimoid_compare__hash_int";
const HASH_FLOAT: &str = "Mimoid_compare__hash_float";
const HASH_STR: &str = "Mimoid_compare__hash_str";
const HASH_STR_LOOP: &str = "Mimoid_compare__hash_str_loop";
const HASH_ARRAY_PUSH: &str = "Mimoid_compare__hash_array_push";
const HASH_LOOP: &str = "Mimoid_compare__hash_loop";
const HASH_QUEUE_MAX: i64 = 256;

/// [`ORDER`] for `<` and the like, which need an order.
const ORDERED: &str = "Mimoid_compare__ordered";
/// The result of [`ORDER`] for two values whose types do not agree on their order (ADR 0311).
const DIFFERS: i64 = 3;

/// Start the line of a type: a variant has `<tag>:<name>` for each constructor, and a record its
/// tag and its fields, in the order written.
pub(crate) const VARIANT: &str = "v";
pub(crate) const RECORD: &str = "r";

/// Ends the name of the function that carries the types of a module from the lowering of the
/// file to [`add_functions`]: each parameter is the line of a type.
pub(crate) const CTOR_ORDER: &str = "ctor_order";

/// Constructors with arguments come after those without.
const WITH_ARGUMENTS: i64 = 1 << 20;

const TAG_STRING: u32 = 0x5354_5200;
const TAG_CLOSURE: u32 = 0x434C_4F53;

/// Build `caml_obj_tag` (`Obj.tag`), mapping immediate ints to `Obj.int_tag` (1000) and
/// runtime headers to their OCaml `Obj` tag (uniform arrays return 0, not `double_array_tag`).
pub(crate) fn obj_tag(registry: &mut CtorRegistry, sym: &str) -> mimoid::frontend_ir::FrontendFunc {
    let tags = [
        ("_ObjTag_BoxedInt", TAG_BOXED_I64, 255_i64),
        ("_ObjTag_Float", TAG_BOXED_F64, 253),
        ("_ObjTag_String", TAG_STRING, 252),
        ("_ObjTag_Bytes", TAG_BYTEARRAY, 252),
        ("_ObjTag_Closure", TAG_CLOSURE, 247),
        ("_ObjTag_Thunk", TAG_THUNK, 246),
        ("_ObjTag_Array", TAG_MUTARRAY, 0),
        ("_ObjTag_Ref", TAG_MUTREF, 0),
    ];
    let mut alts: Vec<FrontendAlt> = tags
        .into_iter()
        .map(|(name, tag, ocaml_tag)| {
            registry.register_fixed(name, tag, 0);
            alt(tag, name, Vec::new(), int(ocaml_tag))
        })
        .collect();
    alts.push(alt(
        mimoid_lang_common::ir::ctor_hash(LAZY),
        LAZY,
        vec!["_c".to_owned(), "_t".to_owned()],
        int(246),
    ));
    let body = if_else(
        p1(PrimOp::ExactIsSmall, var("x")),
        int(1000),
        case_expr(var("x"), alts, Some(int(0))),
    );
    simple_fn(sym, true, vec!["x".to_owned()], body)
}

/// What a value is, by the tag of its header. An immediate is an `Int`, and a tag that is not
/// in [`KINDS`] is a `Constructor`.
#[derive(Clone, Copy)]
enum Kind {
    Constructor,
    Int,
    Float,
    Text,
    Array,
    Ref,
    Functional,
}

const KINDS: [(&str, u32, Kind); 8] = [
    ("_Kind_BoxedInt", TAG_BOXED_I64, Kind::Int),
    ("_Kind_Float", TAG_BOXED_F64, Kind::Float),
    ("_Kind_String", TAG_STRING, Kind::Text),
    ("_Kind_Bytes", TAG_BYTEARRAY, Kind::Text),
    ("_Kind_Array", TAG_MUTARRAY, Kind::Array),
    ("_Kind_Ref", TAG_MUTREF, Kind::Ref),
    ("_Kind_Closure", TAG_CLOSURE, Kind::Functional),
    ("_Kind_Thunk", TAG_THUNK, Kind::Functional),
];

/// Whether the form of `e` says that it is an integer: a literal, or a primitive that returns
/// one.
fn is_int(e: &FrontendExpr) -> bool {
    use PrimOp as P;
    match e {
        FrontendExpr::IntLit(_) | FrontendExpr::BoolLit(_) | FrontendExpr::UnitLit => true,
        FrontendExpr::Prim { op, .. } => matches!(
            op,
            P::Add
                | P::Sub
                | P::Mul
                | P::Div
                | P::Mod
                | P::Neg
                | P::BitAnd
                | P::BitOr
                | P::BitXor
                | P::BitNot
                | P::Shl
                | P::AShr
                | P::LShr
                | P::FloatToInt
                | P::StrLen
                | P::ArrayLen
                | P::BytesLen
                | P::BytesGet
                | P::Eq
                | P::Ne
                | P::Lt
                | P::Le
                | P::Gt
                | P::Ge
                | P::FEq
                | P::FNe
                | P::FLt
                | P::FLe
                | P::FGt
                | P::FGe
                | P::StrEq
        ),
        _ => false,
    }
}

/// `a op b` for one of the six comparison operators, when neither side is known to be a float.
pub(crate) fn operator(
    fresh: &mut Fresh,
    op: &str,
    a: FrontendExpr,
    b: FrontendExpr,
) -> FrontendExpr {
    let int_op = match op {
        "=" => PrimOp::Eq,
        "<>" => PrimOp::Ne,
        "<" => PrimOp::Lt,
        "<=" => PrimOp::Le,
        ">" => PrimOp::Gt,
        _ => PrimOp::Ge,
    };
    if is_int(&a) || is_int(&b) {
        return p2(int_op, a, b);
    }
    let text = |e: &FrontendExpr| matches!(e, FrontendExpr::StrLit(_));
    if text(&a) || text(&b) {
        match op {
            "=" => return p2(PrimOp::StrEq, a, b),
            "<>" => return if_else(p2(PrimOp::StrEq, a, b), bool_lit(false), bool_lit(true)),
            _ => {}
        }
    }
    let (x, y) = (fresh.fresh("_ca"), fresh.fresh("_cb"));
    let function = if matches!(op, "=" | "<>") {
        ORDER
    } else {
        ORDERED
    };
    let order = app(function, vec![var(&x), var(&y)]);
    let general = match op {
        "=" => p2(PrimOp::Eq, order, int(0)),
        "<>" => p2(PrimOp::Ne, order, int(0)),
        "<" => p2(PrimOp::Eq, order, int(-1)),
        "<=" => p2(PrimOp::Le, order, int(0)),
        ">" => p2(PrimOp::Eq, order, int(1)),
        // 0 or 1, not -1 or 2.
        _ => p2(PrimOp::ULe, order, int(1)),
    };
    let body = if_else(
        if_else(small(&x), small(&y), bool_lit(false)),
        p2(int_op, var(&x), var(&y)),
        general,
    );
    let_in(&x, a, let_in(&y, b, body))
}

/// `compare a b`.
pub(crate) fn total(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    app(COMPARE, vec![a, b])
}

/// `a == b`: the same immediate or address, or the same constructor without arguments.
pub(crate) fn same(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    if is_int(&a) || is_int(&b) {
        return p2(PrimOp::Eq, a, b);
    }
    app(SAME, vec![a, b])
}

/// `a != b`.
pub(crate) fn not_same(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    if is_int(&a) || is_int(&b) {
        return p2(PrimOp::Ne, a, b);
    }
    if_else(same(a, b), bool_lit(false), bool_lit(true))
}

fn small(x: &str) -> FrontendExpr {
    p1(PrimOp::ExactIsSmall, var(x))
}

fn alt(tag: u32, name: &str, bindings: Vec<String>, body: FrontendExpr) -> FrontendAlt {
    FrontendAlt {
        tag,
        ctor_name: name.to_owned(),
        bindings,
        body,
    }
}

/// `-1` or `1` as `a` is before or after `b`, else `equal`.
fn sign(a: &str, b: &str, lt: PrimOp, gt: PrimOp, equal: FrontendExpr) -> FrontendExpr {
    if_else(
        p2(lt, var(a), var(b)),
        int(-1),
        if_else(p2(gt, var(a), var(b)), int(1), equal),
    )
}

/// A constructor that the program builds or names in a pattern.
struct UsedCtor {
    name: String,
    tag: u32,
    arity: usize,
    rank: i64,
    /// The order of the fields of a record.
    fields: Fields,
}

#[derive(Clone)]
enum Fields {
    /// As the value holds them.
    Held,
    /// The positions in the value, in the order of the declaration.
    Declared(Vec<usize>),
    /// Two types with these fields declare the two in other orders.
    Differ(String, String),
}

/// What the types of a program say about the order of its constructors.
#[derive(Default)]
struct Orders {
    names: BTreeMap<u32, String>,
    /// The constructors of each type, in the order written.
    variants: Vec<Vec<u32>>,
    records: BTreeMap<u32, Vec<Vec<String>>>,
}

/// The constructors that `e` builds or names in a pattern, by tag, with the numbers of arguments
/// they are built with. A pattern does not give a number: `C _` has one part for any number.
fn used_ctors(e: &FrontendExpr, out: &mut BTreeMap<u32, BTreeSet<usize>>) {
    crate::lower::for_each_expr(e, &mut |e| match e {
        FrontendExpr::MakeCon { tag, fields, .. } => {
            out.entry(*tag).or_default().insert(fields.len());
        }
        FrontendExpr::Case { alts, .. } => {
            for a in alts {
                out.entry(a.tag).or_default();
            }
        }
        _ => {}
    });
}

impl Orders {
    fn read(types: &BTreeSet<String>) -> Self {
        let mut out = Self::default();
        for line in types {
            let mut parts = line.split(' ');
            if parts.next() == Some(RECORD) {
                let tag = parts.next().and_then(|t| t.parse().ok());
                let fields = parts.map(str::to_owned).collect();
                if let Some(tag) = tag {
                    out.records.entry(tag).or_default().push(fields);
                }
                continue;
            }
            let mut ctors = Vec::new();
            for (tag, name) in parts.filter_map(|p| p.split_once(':')) {
                if let Ok(tag) = tag.parse() {
                    out.names.insert(tag, name.to_owned());
                    ctors.push(tag);
                }
            }
            out.variants.push(ctors);
        }
        out
    }

    fn knows(&self, tag: u32) -> bool {
        self.names.contains_key(&tag) || self.records.contains_key(&tag)
    }

    fn fields(&self, tag: u32) -> Fields {
        let Some([first, others @ ..]) = self.records.get(&tag).map(Vec::as_slice) else {
            return Fields::Held;
        };
        let mut pairs = others.iter().flat_map(|other| first.iter().zip(other));
        if let Some((a, b)) = pairs.find(|(a, b)| a != b) {
            return Fields::Differ(a.clone(), b.clone());
        }
        let mut held: Vec<&String> = first.iter().collect();
        held.sort();
        let place = |f: &String| held.iter().position(|h| *h == f);
        Fields::Declared(first.iter().filter_map(place).collect())
    }

    /// The pairs of the constructors in `tags`, all with arguments or all without, that have an
    /// order in some type: the first is before the second.
    fn pairs(&self, tags: &BTreeSet<u32>) -> BTreeSet<(u32, u32)> {
        let mut out = BTreeSet::new();
        for ctors in &self.variants {
            let own: Vec<u32> = ctors.iter().copied().filter(|t| tags.contains(t)).collect();
            for (i, a) in own.iter().enumerate() {
                out.extend(own[i + 1..].iter().map(|b| (*a, *b)));
            }
        }
        out
    }
}

/// The ranks of the constructors in `tags` that some type declares, and the pairs that the ranks
/// do not order as every type does: `Some(true)` when the first is before the second in all of
/// them, `None` when the types do not agree.
type Ranks = (BTreeMap<u32, i64>, BTreeMap<(u32, u32), Option<bool>>);

fn ranks(tags: &BTreeSet<u32>, orders: &Orders) -> Ranks {
    let pairs = orders.pairs(tags);
    let agreed: BTreeSet<(u32, u32)> = pairs
        .iter()
        .filter(|(a, b)| !pairs.contains(&(*b, *a)))
        .copied()
        .collect();
    // In the order written as far as possible: a constructor goes after those before it, and one
    // of a cycle after nothing.
    let mut places: BTreeMap<u32, usize> = BTreeMap::new();
    for tag in orders.variants.iter().flatten() {
        if tags.contains(tag) {
            let next = places.len();
            places.entry(*tag).or_insert(next);
        }
    }
    let mut before: BTreeMap<u32, usize> = BTreeMap::new();
    let mut after: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (a, b) in &agreed {
        *before.entry(*b).or_default() += 1;
        after.entry(*a).or_default().push(*b);
    }
    let mut left: BTreeSet<(usize, u32)> = places.iter().map(|(t, at)| (*at, *t)).collect();
    let mut ready = left.clone();
    ready.retain(|(_, t)| !before.contains_key(t));
    let mut out = BTreeMap::new();
    while let Some(next) = ready.pop_first().or_else(|| left.first().copied()) {
        if !left.remove(&next) {
            continue;
        }
        out.insert(next.1, i64::try_from(out.len()).unwrap_or(i64::MAX));
        for b in after.get(&next.1).into_iter().flatten() {
            let count = before.entry(*b).or_default();
            *count = count.saturating_sub(1);
            if *count == 0 {
                ready.insert((places[b], *b));
            }
        }
    }
    let mut special = BTreeMap::new();
    for (a, b) in &pairs {
        if !agreed.contains(&(*a, *b)) {
            special.insert((*a, *b), None);
        } else if out[a] > out[b] {
            special.insert((*a, *b), Some(true));
            special.insert((*b, *a), Some(false));
        }
    }
    (out, special)
}

/// Add the types of the library modules that declare a constructor in `tags` that no type of the
/// program does. The program can name a constructor of a module of which it calls no function.
fn add_library_types(
    tags: impl Iterator<Item = u32>,
    types: &mut BTreeSet<String>,
) -> Result<(), String> {
    let known = Orders::read(types);
    let modules: BTreeSet<usize> = tags
        .filter(|t| !known.knows(*t))
        .flat_map(crate::lower::library_modules)
        .collect();
    for i in modules {
        types.extend(crate::lower::library_types(i)?);
    }
    Ok(())
}

/// Take the functions [`CTOR_ORDER`] out of `mods`, and add the comparison functions that the
/// program calls.
pub(crate) fn add_functions(mods: &mut Vec<FrontendCoreModule>) -> Result<(), String> {
    let mut types = BTreeSet::new();
    for m in mods.iter_mut() {
        let hidden = |name: &str| name.ends_with(&format!(" {CTOR_ORDER}"));
        for f in &m.funcs {
            if hidden(&f.name) {
                types.extend(f.params.iter().cloned());
            }
        }
        m.funcs.retain(|f| !hidden(&f.name));
    }
    let (mut order, mut identity, mut obj_size, mut hash, mut string_hash) =
        (false, false, false, false, false);
    let mut used = BTreeMap::new();
    for f in mods.iter().flat_map(|m| &m.funcs) {
        crate::lower::for_each_ref(&f.body, &mut |name| {
            order |= [COMPARE, ORDER, ORDERED].contains(&name.as_str());
            identity |= name == SAME;
            obj_size |= name == OBJ_SIZE;
            hash |= name == HASH;
            string_hash |= name == STRING_HASH;
        });
    }
    if !order && !identity && !obj_size && !hash && !string_hash {
        return Ok(());
    }
    let mut ctors = Vec::new();
    let mut pairs = Pairs {
        special: BTreeMap::new(),
        names: BTreeMap::new(),
    };
    if order || identity || obj_size || hash {
        for f in mods.iter().flat_map(|m| &m.funcs) {
            used_ctors(&f.body, &mut used);
        }
        let mut declared: BTreeMap<u32, (&str, usize)> = BTreeMap::new();
        for c in mods.iter().flat_map(|m| &m.ctors) {
            let entry = declared.entry(c.tag).or_insert((&c.name, c.arity));
            entry.1 = entry.1.max(c.arity);
        }
        add_library_types(used.keys().copied(), &mut types)?;
        let orders = Orders::read(&types);
        ctors = used
            .iter()
            .filter_map(|(tag, arities)| {
                let (name, declared) = *declared.get(tag)?;
                Some(UsedCtor {
                    name: name.to_owned(),
                    tag: *tag,
                    // Nothing builds a constructor without a number, so any number will do.
                    arity: arities.last().copied().unwrap_or(declared),
                    // An exception is in no type: its rank is its tag.
                    rank: match name {
                        "None" | "Nil" | "Some" | "_Cons" => 0,
                        _ => i64::from(*tag),
                    },
                    fields: orders.fields(*tag),
                })
            })
            .collect();
        let mut special = BTreeMap::new();
        for with_arguments in [false, true] {
            let mut own: Vec<&mut UsedCtor> = ctors
                .iter_mut()
                .filter(|c| (c.arity > 0) == with_arguments)
                .collect();
            let (ranks, spec) = ranks(&own.iter().map(|c| c.tag).collect(), &orders);
            special.extend(spec);
            for c in &mut own {
                if let Some(rank) = ranks.get(&c.tag) {
                    c.rank = *rank;
                }
                if with_arguments && c.rank < WITH_ARGUMENTS {
                    c.rank += WITH_ARGUMENTS;
                }
            }
        }
        pairs = Pairs {
            special,
            names: orders.names,
        };
    }
    let module = comparison_module(&ctors, &pairs, order, identity, obj_size, hash, string_hash);
    mods.push(module);
    Ok(())
}

/// The pairs of constructors that their ranks do not order.
struct Pairs {
    special: BTreeMap<(u32, u32), Option<bool>>,
    names: BTreeMap<u32, String>,
}

/// The module of the comparison and structural hash functions.
fn comparison_module(
    ctors: &[UsedCtor],
    pairs: &Pairs,
    order: bool,
    identity: bool,
    obj_size: bool,
    hash: bool,
    string_hash: bool,
) -> FrontendCoreModule {
    let mut f = Fresh::with_prefix("Mimoid_compare__");
    let mut registry = CtorRegistry::new();
    for c in ctors {
        registry.register_fixed(c.name.clone(), c.tag, c.arity);
    }
    lazy_value::register(&mut registry);
    let mut funcs = Vec::new();
    if identity {
        // The constructors without arguments, numbered.
        let constants = ctors
            .iter()
            .filter(|c| c.arity == 0)
            .zip(0..)
            .map(|(c, i)| alt(c.tag, &c.name, Vec::new(), int(i)))
            .collect();
        funcs.push(simple_fn(
            CONSTANT,
            true,
            vec!["x".into()],
            case_expr(var("x"), constants, Some(int(-1))),
        ));
        let constant = |x: &str| app(CONSTANT, vec![var(x)]);
        let same = let_in(
            "ca",
            constant("a"),
            if_else(
                p2(PrimOp::Lt, var("ca"), int(0)),
                bool_lit(false),
                p2(PrimOp::Eq, var("ca"), constant("b")),
            ),
        );
        let immediate = if_else(small("a"), bool_lit(true), small("b"));
        funcs.push(simple_fn(
            SAME,
            true,
            vec!["a".into(), "b".into()],
            if_else(
                p2(PrimOp::Eq, var("a"), var("b")),
                bool_lit(true),
                if_else(immediate, bool_lit(false), same),
            ),
        ));
    }
    if order || obj_size || hash {
        for (name, tag, _) in KINDS {
            registry.register_fixed(name, tag, 0);
        }
    }
    if hash || string_hash {
        push_hash(&mut f, ctors, hash, &mut funcs);
    }
    if obj_size {
        let word_words = |len: FrontendExpr| p2(PrimOp::Div, p2(PrimOp::Add, len, int(8)), int(8));
        let mut alts: Vec<FrontendAlt> = KINDS
            .iter()
            .map(|(name, tag, _)| {
                let body = match *tag {
                    TAG_MUTARRAY => p1(PrimOp::ArrayLen, var("x")),
                    TAG_BYTEARRAY => word_words(p1(PrimOp::BytesLen, var("x"))),
                    TAG_STRING => word_words(p1(PrimOp::StrLen, var("x"))),
                    TAG_CLOSURE => int(2),
                    _ => int(1),
                };
                alt(*tag, name, Vec::new(), body)
            })
            .collect();
        for c in ctors {
            if KINDS.iter().any(|(_, t, _)| *t == c.tag) {
                continue;
            }
            let fields = (0..c.arity).map(|_| f.fresh("_u")).collect();
            alts.push(alt(c.tag, &c.name, fields, int(c.arity as i64)));
        }
        let body = if_else(small("x"), int(0), case_expr(var("x"), alts, Some(int(0))));
        funcs.push(simple_fn(OBJ_SIZE, true, vec!["x".into()], body));
    }
    if order {
        let kinds = KINDS
            .iter()
            .map(|(name, tag, kind)| alt(*tag, name, Vec::new(), int(*kind as i64)))
            .collect();
        funcs.push(simple_fn(
            KIND,
            true,
            vec!["x".into()],
            if_else(
                small("x"),
                int(Kind::Int as i64),
                case_expr(var("x"), kinds, Some(int(Kind::Constructor as i64))),
            ),
        ));
        let ranks = ctors
            .iter()
            .map(|c| {
                let fields = (0..c.arity).map(|_| f.fresh("_u")).collect();
                alt(c.tag, &c.name, fields, int(c.rank))
            })
            .collect();
        funcs.push(simple_fn(
            RANK,
            true,
            vec!["x".into()],
            case_expr(var("x"), ranks, Some(functional())),
        ));
        push_order(COMPARE, true, ctors, pairs, &mut f, &mut funcs);
        push_order(ORDER, false, ctors, pairs, &mut f, &mut funcs);
        let ab = || vec![var("a"), var("b")];
        let is_known = pairs.special.values().all(Option::is_some)
            && ctors
                .iter()
                .all(|c| !matches!(c.fields, Fields::Differ(..)));
        let body = if is_known {
            app(ORDER, ab())
        } else {
            // The total order stops at the same place, with the names.
            let differs = p2(PrimOp::Eq, var("r"), int(DIFFERS));
            let_in(
                "r",
                app(ORDER, ab()),
                if_else(differs, app(COMPARE, ab()), var("r")),
            )
        };
        let params = vec!["a".to_owned(), "b".to_owned()];
        funcs.push(simple_fn(ORDERED, true, params, body));
    }
    make_module("ocaml", registry, funcs)
}

fn functional() -> FrontendExpr {
    externs::invalid_arg("compare: functional value")
}

/// Stop the program: the types do not agree on the order of `a` and `b`.
fn stop(f: &mut Fresh, a: &str, b: &str) -> FrontendExpr {
    let (a, b) = (a.min(b), a.max(b));
    let text = format!("the order of `{a}` and `{b}` differs between types");
    unsupported(f, &text)
}

/// The order of two values of a constructor whose fields two types declare in other orders.
/// `parts` are the orders of the fields: one that is not 0 gives the result. An order that
/// raises, for a function, is [`RAISED`]: the first of two fields says whether it raises.
fn unordered_fields(
    f: &mut Fresh,
    total: bool,
    parts: Vec<FrontendExpr>,
    (a, b): (&str, &str),
) -> FrontendExpr {
    const RAISED: i64 = 4;
    let names: Vec<String> = parts.iter().map(|_| f.fresh("_r")).collect();
    let is = |x: &str, n: i64| p2(PrimOp::Eq, var(x), int(n));
    // `d` is the only result so far that is not 0, and `x` whether a field raised.
    let (mut d, mut x) = (f.fresh("_d"), f.fresh("_e"));
    let mut lets = vec![(d.clone(), int(0)), (x.clone(), int(0))];
    let (mut many, mut last) = (f.fresh("_m"), Vec::new());
    lets.push((many.clone(), int(0)));
    for r in &names {
        let (d2, x2, m2) = (f.fresh("_d"), f.fresh("_e"), f.fresh("_m"));
        let equal = || if_else(is(r, 0), bool_lit(true), is(r, RAISED));
        last.push((
            m2.clone(),
            if_else(
                if_else(equal(), bool_lit(true), is(&d, 0)),
                var(&many),
                int(1),
            ),
        ));
        last.push((d2.clone(), if_else(equal(), var(&d), var(r))));
        last.push((x2.clone(), if_else(is(r, RAISED), int(1), var(&x))));
        (d, x, many) = (d2, x2, m2);
    }
    let two = if total { stop(f, a, b) } else { int(DIFFERS) };
    let raised = if_else(is(&d, 0), functional(), stop(f, a, b));
    let result = if_else(is(&x, 1), raised, if_else(is(&many, 1), two, var(&d)));
    for (r, part) in names.iter().zip(parts) {
        let part = try_catch(part, f.fresh("_x"), int(RAISED));
        lets.push((r.clone(), part));
    }
    lets.extend(last);
    lets.into_iter()
        .rev()
        .fold(result, |body, (v, e)| let_in(v, e, body))
}

/// The order of two constructors that are not the same.
fn constructor_order(
    f: &mut Fresh,
    total: bool,
    ctors: &[UsedCtor],
    pairs: &Pairs,
) -> FrontendExpr {
    let by_rank = sign("ra", "rb", PrimOp::Lt, PrimOp::Gt, int(0));
    let of = |x: &str| app(RANK, vec![var(x)]);
    let by_rank = let_in("ra", of("a"), let_in("rb", of("b"), by_rank));
    let find = |tag: u32| ctors.iter().find(|c| c.tag == tag);
    let mut by_first: BTreeMap<u32, Vec<FrontendAlt>> = BTreeMap::new();
    for ((a, b), is_before) in &pairs.special {
        let Some(second) = find(*b) else {
            continue;
        };
        let name = |t: &u32| pairs.names.get(t).map_or("_", String::as_str);
        let body = match is_before {
            Some(true) => int(-1),
            Some(false) => int(1),
            None if total => stop(f, name(a), name(b)),
            None => int(DIFFERS),
        };
        let parts = (0..second.arity).map(|_| f.fresh("_u")).collect();
        let alts = by_first.entry(*a).or_default();
        alts.push(alt(*b, &second.name, parts, body));
    }
    let mut firsts = Vec::new();
    for (tag, alts) in by_first {
        if let Some(first) = find(tag) {
            let parts = (0..first.arity).map(|_| f.fresh("_u")).collect();
            let inner = case_expr(var("b"), alts, Some(by_rank.clone()));
            firsts.push(alt(tag, &first.name, parts, inner));
        }
    }
    if firsts.is_empty() {
        by_rank
    } else {
        case_expr(var("a"), firsts, Some(by_rank))
    }
}

/// Add the function `name` that compares two values, for the total order (`total`) or not.
fn push_order(
    name: &str,
    total: bool,
    ctors: &[UsedCtor],
    pairs: &Pairs,
    f: &mut Fresh,
    funcs: &mut Vec<mimoid::frontend_ir::FrontendFunc>,
) {
    let params = || vec!["a".to_owned(), "b".to_owned()];
    let (fields, items, other) = (
        format!("{name}_fields"),
        format!("{name}_items"),
        format!("{name}_other"),
    );
    let ab = |f: &str| app(f, vec![var("a"), var("b")]);
    let both = |k: Kind| p2(PrimOp::Eq, var("ka"), int(k as i64));

    // Two values that are not immediate: the fields of two values of the same constructor, from
    // left to right. The last one is a tail call, so a long list does not use the stack.
    let mut same_ctor: Vec<FrontendAlt> = ctors
        .iter()
        .filter(|c| c.arity > 0 && c.name != LAZY)
        .map(|c| {
            let arity = c.arity;
            let xs: Vec<String> = (0..arity).map(|_| f.fresh("_x")).collect();
            let ys: Vec<String> = (0..arity).map(|_| f.fresh("_y")).collect();
            let compare = |i: usize| app(name, vec![var(&xs[i]), var(&ys[i])]);
            let mut in_order = |order: Vec<usize>| {
                let next = |rest: Option<FrontendExpr>, i: usize| {
                    let Some(rest) = rest else {
                        return Some(compare(i));
                    };
                    let r = f.fresh("_r");
                    let next = if_else(p2(PrimOp::Eq, var(&r), int(0)), rest, var(&r));
                    Some(let_in(&r, compare(i), next))
                };
                order
                    .into_iter()
                    .rev()
                    .fold(None, next)
                    .unwrap_or_else(|| int(0))
            };
            let body = match &c.fields {
                Fields::Declared(order) if order.len() == arity => in_order(order.clone()),
                Fields::Differ(a, b) => {
                    let parts = (0..arity).map(compare).collect();
                    unordered_fields(f, total, parts, (a, b))
                }
                _ => in_order((0..arity).collect()),
            };
            let inner = case_expr(
                var("b"),
                vec![alt(c.tag, &c.name, ys, body)],
                Some(ab(&other)),
            );
            alt(c.tag, &c.name, xs, inner)
        })
        .collect();
    // Two lazy values are compared by their values, and are not computed for it (ADR 0298).
    if let Some(c) = ctors.iter().find(|c| c.name == LAZY) {
        let known = if_else(
            lazy_value::is_known(f, var("a")),
            lazy_value::is_known(f, var("b")),
            bool_lit(false),
        );
        let value = |f: &mut Fresh, x: &str| lazy_value::force_keeping_errors(f, var(x));
        let values = app(name, vec![value(f, "a"), value(f, "b")]);
        let parts = (0..c.arity).map(|_| f.fresh("_u")).collect();
        let body = if_else(known, values, functional());
        same_ctor.push(alt(c.tag, &c.name, parts, body));
    }
    funcs.push(simple_fn(
        &fields,
        true,
        params(),
        case_expr(var("a"), same_ctor, Some(ab(&other))),
    ));

    // Two arrays of the same length, from the index `i`.
    let item = |x: &str| p2(PrimOp::ArrayGet, var(x), var("i"));
    let next = p2(PrimOp::Add, var("i"), int(1));
    funcs.push(simple_fn(
        &items,
        true,
        vec!["a".into(), "b".into(), "i".into()],
        if_else(
            p2(PrimOp::Ge, var("i"), p1(PrimOp::ArrayLen, var("a"))),
            int(0),
            let_in(
                "r",
                app(name, vec![item("a"), item("b")]),
                if_else(
                    p2(PrimOp::Eq, var("r"), int(0)),
                    app(&items, vec![var("a"), var("b"), next]),
                    var("r"),
                ),
            ),
        ),
    ));

    // Every other pair of values.
    let is_nan = |x: &str| p2(PrimOp::FNe, var(x), var(x));
    let no_order = if total {
        if_else(
            is_nan("a"),
            if_else(is_nan("b"), int(0), int(-1)),
            if_else(is_nan("b"), int(1), int(0)),
        )
    } else {
        if_else(is_nan("a"), int(2), if_else(is_nan("b"), int(2), int(0)))
    };
    let of = |f: &str, x: &str| app(f, vec![var(x)]);
    let arrays = let_in(
        "la",
        p1(PrimOp::ArrayLen, var("a")),
        let_in(
            "lb",
            p1(PrimOp::ArrayLen, var("b")),
            sign(
                "la",
                "lb",
                PrimOp::Lt,
                PrimOp::Gt,
                app(&items, vec![var("a"), var("b"), int(0)]),
            ),
        ),
    );
    let cell = |x: &str| prim(PrimOp::RefGet, vec![var(x)]);
    let ctors_differ = constructor_order(f, total, ctors, pairs);
    let ints = || sign("a", "b", PrimOp::Lt, PrimOp::Gt, int(0));
    let same_kind = [
        (Kind::Int, ints()),
        (
            Kind::Float,
            sign("a", "b", PrimOp::FLt, PrimOp::FGt, no_order),
        ),
        (
            Kind::Text,
            externs::compare_strings(f, &[var("a"), var("b")]),
        ),
        (Kind::Array, arrays),
        (Kind::Ref, app(name, vec![cell("a"), cell("b")])),
        (Kind::Constructor, ctors_differ),
    ]
    .into_iter()
    .rev()
    .fold(functional(), |rest, (k, e)| if_else(both(k), e, rest));
    let different = if_else(both(Kind::Int), int(-1), int(1));
    funcs.push(simple_fn(
        &other,
        true,
        params(),
        let_in(
            "ka",
            of(KIND, "a"),
            let_in(
                "kb",
                of(KIND, "b"),
                if_else(p2(PrimOp::Ne, var("ka"), var("kb")), different, same_kind),
            ),
        ),
    ));

    let immediates = if_else(
        small("a"),
        if_else(small("b"), ints(), ab(&other)),
        if_else(small("b"), ab(&other), ab(&fields)),
    );
    let whole = if total {
        // `compare f f` is 0, though a function has no order.
        if_else(p2(PrimOp::Eq, var("a"), var("b")), int(0), immediates)
    } else {
        immediates
    };
    funcs.push(simple_fn(name, true, params(), whole));
}

fn u32_mask(x: FrontendExpr) -> FrontendExpr {
    p2(PrimOp::BitAnd, x, int(0xFFFF_FFFF))
}

fn mul_u32_const(f: &mut Fresh, x: FrontendExpr, c: u32) -> FrontendExpr {
    let xn = f.fresh("_m");
    let c_lo = int(i64::from(c & 0xFFFF));
    let c_hi = int(i64::from(c >> 16));
    let x_lo = p2(PrimOp::BitAnd, var(&xn), int(0xFFFF));
    let x_hi = p2(PrimOp::LShr, var(&xn), int(16));
    let lo = p2(PrimOp::Mul, x_lo.clone(), c_lo.clone());
    let mid = p2(
        PrimOp::BitAnd,
        p2(
            PrimOp::Add,
            p2(PrimOp::Mul, x_hi, c_lo),
            p2(PrimOp::Mul, x_lo, c_hi),
        ),
        int(0xFFFF),
    );
    let prod = u32_mask(p2(PrimOp::Add, lo, p2(PrimOp::Shl, mid, int(16))));
    let_in(xn, u32_mask(x), prod)
}

fn rotl32(f: &mut Fresh, x: FrontendExpr, n: i64) -> FrontendExpr {
    let xn = f.fresh("_r");
    let left = u32_mask(p2(PrimOp::Shl, var(&xn), int(n)));
    let right = p2(PrimOp::LShr, var(&xn), int(32 - n));
    let_in(xn, u32_mask(x), p2(PrimOp::BitOr, left, right))
}

fn push_hash(
    f: &mut Fresh,
    ctors: &[UsedCtor],
    full_hash: bool,
    funcs: &mut Vec<mimoid::frontend_ir::FrontendFunc>,
) {
    // MurmurHash3 round (`runtime/hash.c`: `MIX` and `FINAL_MIX`).
    let d1 = mul_u32_const(f, var("d"), 0xcc9e_2d51);
    let d2 = rotl32(f, d1, 15);
    let d3 = mul_u32_const(f, d2, 0x1b87_3593);
    let h1 = u32_mask(p2(PrimOp::BitXor, u32_mask(var("h")), d3));
    let h2 = rotl32(f, h1, 13);
    let h3 = u32_mask(p2(PrimOp::Add, mul_u32_const(f, h2, 5), int(0xe654_6b64)));
    funcs.push(simple_fn(HASH_MIX, false, vec!["h".into(), "d".into()], h3));

    let hf0 = u32_mask(var("h"));
    let hf1 = let_in(
        "h0",
        hf0,
        p2(
            PrimOp::BitXor,
            var("h0"),
            p2(PrimOp::LShr, var("h0"), int(16)),
        ),
    );
    let hf2 = let_in("h1", hf1, mul_u32_const(f, var("h1"), 0x85eb_ca6b));
    let hf3 = let_in(
        "h2",
        hf2,
        p2(
            PrimOp::BitXor,
            var("h2"),
            p2(PrimOp::LShr, var("h2"), int(13)),
        ),
    );
    let hf4 = let_in("h3", hf3, mul_u32_const(f, var("h3"), 0xc2b2_ae35));
    let hf5 = let_in(
        "h4",
        hf4,
        p2(
            PrimOp::BitAnd,
            p2(
                PrimOp::BitXor,
                var("h4"),
                p2(PrimOp::LShr, var("h4"), int(16)),
            ),
            int(0x3FFF_FFFF),
        ),
    );
    funcs.push(simple_fn(HASH_FINAL, false, vec!["h".into()], hf5));

    // String/bytes hashing (`caml_hash_mix_string`).
    let byte_at = |offset: i64| {
        p2(
            PrimOp::BytesGet,
            var("s"),
            p2(PrimOp::Add, var("i"), int(offset)),
        )
    };
    let word = p2(
        PrimOp::BitOr,
        byte_at(0),
        p2(
            PrimOp::BitOr,
            p2(PrimOp::Shl, byte_at(1), int(8)),
            p2(
                PrimOp::BitOr,
                p2(PrimOp::Shl, byte_at(2), int(16)),
                p2(PrimOp::Shl, byte_at(3), int(24)),
            ),
        ),
    );
    let rem = p2(PrimOp::Sub, var("len"), var("i"));
    let tail_word = p2(
        PrimOp::BitOr,
        byte_at(0),
        p2(
            PrimOp::BitOr,
            if_else(
                p2(PrimOp::Ge, var("rem"), int(2)),
                p2(PrimOp::Shl, byte_at(1), int(8)),
                int(0),
            ),
            if_else(
                p2(PrimOp::Ge, var("rem"), int(3)),
                p2(PrimOp::Shl, byte_at(2), int(16)),
                int(0),
            ),
        ),
    );
    let len_xor = |hx: FrontendExpr| u32_mask(p2(PrimOp::BitXor, hx, u32_mask(var("len"))));
    let tail = let_in(
        "rem",
        rem,
        if_else(
            p2(PrimOp::Eq, var("rem"), int(0)),
            len_xor(var("h")),
            len_xor(app(HASH_MIX, vec![var("h"), tail_word])),
        ),
    );
    let str_loop = if_else(
        p2(PrimOp::Le, p2(PrimOp::Add, var("i"), int(4)), var("len")),
        app(
            HASH_STR_LOOP,
            vec![
                app(HASH_MIX, vec![var("h"), word]),
                var("s"),
                p2(PrimOp::Add, var("i"), int(4)),
                var("len"),
            ],
        ),
        tail,
    );
    funcs.push(simple_fn(
        HASH_STR_LOOP,
        false,
        vec!["h".into(), "s".into(), "i".into(), "len".into()],
        str_loop,
    ));
    funcs.push(simple_fn(
        HASH_STR,
        false,
        vec!["h".into(), "s".into()],
        app(
            HASH_STR_LOOP,
            vec![var("h"), var("s"), int(0), p1(PrimOp::BytesLen, var("s"))],
        ),
    ));
    funcs.push(simple_fn(
        STRING_HASH,
        true,
        vec!["seed".into(), "s".into()],
        app(
            HASH_FINAL,
            vec![app(HASH_STR, vec![u32_mask(var("seed")), var("s")])],
        ),
    ));

    if !full_hash {
        return;
    }

    // Integer hashing: matches OCaml 64-bit `caml_hash_mix_intnat` on 32-bit-range ints and also
    // mixes upper 32 bits for 63/64-bit ints (`Int64.t`).
    let int_lo = u32_mask(p2(PrimOp::BitOr, p2(PrimOp::Shl, var("x"), int(1)), int(1)));
    let int_h1 = app(HASH_MIX, vec![var("h"), int_lo]);
    let hi_sign = p2(PrimOp::AShr, var("x"), int(31));
    let fits_i32 = if_else(
        p2(PrimOp::Eq, hi_sign.clone(), int(0)),
        bool_lit(true),
        p2(PrimOp::Eq, hi_sign, int(-1)),
    );
    let int_hi = u32_mask(p2(PrimOp::LShr, var("x"), int(32)));
    funcs.push(simple_fn(
        HASH_INT,
        false,
        vec!["h".into(), "x".into()],
        let_in(
            "h1",
            int_h1,
            if_else(fits_i32, var("h1"), app(HASH_MIX, vec![var("h1"), int_hi])),
        ),
    ));

    // Float hashing (`caml_hash_mix_float`): `-0.0` hashes like `0.0`, all `NaN`s canonicalize.
    let fbits = if_else(
        p2(PrimOp::FEq, var("x"), float_lit(0.0)),
        int(0),
        if_else(
            p2(PrimOp::FNe, var("x"), var("x")),
            int(0x7FF0_0000_0000_0001_u64 as i64),
            p1(PrimOp::FloatToBits, var("x")),
        ),
    );
    let float_body = let_in(
        "bits",
        fbits,
        app(
            HASH_MIX,
            vec![
                app(HASH_MIX, vec![var("h"), u32_mask(var("bits"))]),
                u32_mask(p2(PrimOp::LShr, var("bits"), int(32))),
            ],
        ),
    );
    funcs.push(simple_fn(
        HASH_FLOAT,
        false,
        vec!["h".into(), "x".into()],
        float_body,
    ));

    // Enqueue elements of `arr` into `q` up to `max_q`.
    let push_cond = if_else(
        p2(PrimOp::Ge, var("i"), var("len")),
        bool_lit(false),
        p2(PrimOp::Lt, var("wr"), var("max_q")),
    );
    let push_step = let_in(
        "_s",
        prim(
            PrimOp::ArraySet,
            vec![
                var("q"),
                var("wr"),
                p2(PrimOp::ArrayGet, var("arr"), var("i")),
            ],
        ),
        app(
            HASH_ARRAY_PUSH,
            vec![
                var("q"),
                var("max_q"),
                p2(PrimOp::Add, var("wr"), int(1)),
                var("arr"),
                p2(PrimOp::Add, var("i"), int(1)),
                var("len"),
            ],
        ),
    );
    funcs.push(simple_fn(
        HASH_ARRAY_PUSH,
        false,
        vec![
            "q".into(),
            "max_q".into(),
            "wr".into(),
            "arr".into(),
            "i".into(),
            "len".into(),
        ],
        if_else(push_cond, push_step, var("wr")),
    ));

    let next_iter = |wr_expr: FrontendExpr, dec: i64, h_expr: FrontendExpr| {
        app(
            HASH_LOOP,
            vec![
                var("q"),
                var("max_q"),
                var("rd1"),
                wr_expr,
                p2(PrimOp::Sub, var("num"), int(dec)),
                h_expr,
            ],
        )
    };
    let enqueue_one = |val: FrontendExpr, dec: i64, h_expr: FrontendExpr| {
        let wr_next = if_else(
            p2(PrimOp::Lt, var("wr"), var("max_q")),
            let_in(
                "_eq",
                prim(PrimOp::ArraySet, vec![var("q"), var("wr"), val]),
                p2(PrimOp::Add, var("wr"), int(1)),
            ),
            var("wr"),
        );
        next_iter(wr_next, dec, h_expr)
    };

    let mut alts = Vec::new();
    for (name, tag, kind) in KINDS {
        let body = match kind {
            Kind::Int => next_iter(var("wr"), 1, app(HASH_INT, vec![var("h"), var("v")])),
            Kind::Float => next_iter(var("wr"), 1, app(HASH_FLOAT, vec![var("h"), var("v")])),
            Kind::Text => next_iter(var("wr"), 1, app(HASH_STR, vec![var("h"), var("v")])),
            Kind::Ref => {
                let h_ref = app(HASH_MIX, vec![var("h"), int(1 << 10)]);
                enqueue_one(p1(PrimOp::RefGet, var("v")), 1, h_ref)
            }
            Kind::Array => {
                let arr_len = p1(PrimOp::ArrayLen, var("v"));
                let header = u32_mask(p2(PrimOp::Shl, var("alen"), int(10)));
                let wr_arr = app(
                    HASH_ARRAY_PUSH,
                    vec![
                        var("q"),
                        var("max_q"),
                        var("wr"),
                        var("v"),
                        int(0),
                        var("alen"),
                    ],
                );
                let_in(
                    "alen",
                    arr_len,
                    next_iter(wr_arr, 1, app(HASH_MIX, vec![var("h"), header])),
                )
            }
            Kind::Functional => next_iter(var("wr"), 0, var("h")),
            Kind::Constructor => unreachable!(),
        };
        alts.push(alt(tag, name, Vec::new(), body));
    }

    if let Some(c) = ctors.iter().find(|c| c.name == LAZY) {
        let fields = (0..c.arity).map(|_| f.fresh("_u")).collect();
        let forced = lazy_value::force_keeping_errors(f, var("v"));
        let body = if_else(
            lazy_value::is_known(f, var("v")),
            enqueue_one(forced, 0, var("h")),
            next_iter(var("wr"), 0, var("h")),
        );
        alts.push(alt(c.tag, &c.name, fields, body));
    }

    for c in ctors {
        if c.name == LAZY || KINDS.iter().any(|(_, t, _)| *t == c.tag) {
            continue;
        }
        if c.arity == 0 {
            alts.push(alt(
                c.tag,
                &c.name,
                Vec::new(),
                next_iter(var("wr"), 1, app(HASH_INT, vec![var("h"), int(c.rank)])),
            ));
            continue;
        }
        let field_vars: Vec<String> = (0..c.arity).map(|_| f.fresh("_hf")).collect();
        let ordered_indices: Vec<usize> = match &c.fields {
            Fields::Declared(order) if order.len() == c.arity => order.clone(),
            _ => (0..c.arity).collect(),
        };
        let header = (((c.arity as i64) << 10) | (c.rank & 0xFF)) & 0xFFFF_FFFF;
        let h_hdr = app(HASH_MIX, vec![var("h"), int(header)]);
        let wr_var = f.fresh("_wr");
        let call = next_iter(var(&wr_var), 1, h_hdr);
        let body = ordered_indices.into_iter().rev().fold(call, |rest, idx| {
            let push = if_else(
                p2(PrimOp::Lt, var(&wr_var), var("max_q")),
                let_in(
                    "_pf",
                    prim(
                        PrimOp::ArraySet,
                        vec![var("q"), var(&wr_var), var(&field_vars[idx])],
                    ),
                    p2(PrimOp::Add, var(&wr_var), int(1)),
                ),
                var(&wr_var),
            );
            let_in(&wr_var, push, rest)
        });
        let init_wr = let_in(&wr_var, var("wr"), body);
        alts.push(alt(c.tag, &c.name, field_vars, init_wr));
    }

    let dispatch = if_else(
        small("v"),
        next_iter(var("wr"), 1, app(HASH_INT, vec![var("h"), var("v")])),
        case_expr(var("v"), alts, Some(next_iter(var("wr"), 0, var("h")))),
    );
    let loop_cond = if_else(
        p2(PrimOp::Ge, var("rd"), var("wr")),
        bool_lit(false),
        p2(PrimOp::Gt, var("num"), int(0)),
    );
    let loop_body = if_else(
        loop_cond,
        let_in(
            "v",
            p2(PrimOp::ArrayGet, var("q"), var("rd")),
            let_in("rd1", p2(PrimOp::Add, var("rd"), int(1)), dispatch),
        ),
        app(HASH_FINAL, vec![var("h")]),
    );
    funcs.push(simple_fn(
        HASH_LOOP,
        false,
        vec![
            "q".into(),
            "max_q".into(),
            "rd".into(),
            "wr".into(),
            "num".into(),
            "h".into(),
        ],
        loop_body,
    ));

    let max_q_expr = if_else(
        p2(PrimOp::Lt, var("limit"), int(1)),
        int(1),
        if_else(
            p2(PrimOp::Gt, var("limit"), int(HASH_QUEUE_MAX)),
            int(HASH_QUEUE_MAX),
            var("limit"),
        ),
    );
    let hash_body = if_else(
        p2(PrimOp::Le, var("count"), int(0)),
        app(HASH_FINAL, vec![u32_mask(var("seed"))]),
        let_in(
            "max_q",
            max_q_expr,
            let_in(
                "q",
                p2(PrimOp::ArrayNew, var("max_q"), int(0)),
                let_in(
                    "_q0",
                    prim(PrimOp::ArraySet, vec![var("q"), int(0), var("obj")]),
                    app(
                        HASH_LOOP,
                        vec![
                            var("q"),
                            var("max_q"),
                            int(0),
                            int(1),
                            var("count"),
                            u32_mask(var("seed")),
                        ],
                    ),
                ),
            ),
        ),
    );
    funcs.push(simple_fn(
        HASH,
        true,
        vec!["count".into(), "limit".into(), "seed".into(), "obj".into()],
        hash_body,
    ));
}
